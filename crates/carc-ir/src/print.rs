// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Stable textual form of a [`Design`], used for golden tests.
//!
//! The text is deterministic: ids are positional, types are listed in table order, and source
//! locations are not printed.

use crate::body::*;
use crate::design::*;
use crate::ops::*;
use crate::place::*;
use crate::types::*;
use std::fmt::Write;

/// Print a whole design.
pub fn print(d: &Design) -> String {
    let mut out = String::new();
    let mut p = Printer { d, out: &mut out };
    p.design();
    out
}

struct Printer<'a> {
    d: &'a Design,
    out: &'a mut String,
}

fn cbits(c: &ConstBits) -> String {
    let s = if c.signed { "s" } else { "" };
    if c.has_unknown() {
        let mut t = String::new();
        for i in (0..c.width).rev() {
            let w = (i / 64) as usize;
            let b = i % 64;
            let v = (c.value[w] >> b) & 1;
            let u = (c.unknown[w] >> b) & 1;
            t.push(match (v, u) {
                (0, 0) => '0',
                (1, 0) => '1',
                (0, 1) => 'x',
                _ => 'z',
            });
        }
        format!("{}'{s}b{t}", c.width)
    } else {
        let mut t = String::new();
        let nd = c.width.div_ceil(4);
        for i in (0..nd).rev() {
            let bit = i * 4;
            let w = (bit / 64) as usize;
            let nib = (c.value[w] >> (bit % 64)) & 0xf;
            t.push(char::from_digit(nib as u32, 16).unwrap());
        }
        format!("{}'{s}h{t}", c.width)
    }
}

fn hier(h: &HierPath) -> String {
    let mut s = match h.root {
        HierRoot::Up(n) => format!("up{n}"),
        HierRoot::Top(n) => format!("top{n}"),
    };
    for st in &h.steps {
        let _ = write!(s, ".c{st}");
    }
    s
}

impl Printer<'_> {
    fn w(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn ty(&self, t: &Type) -> String {
        let id = |i: &TypeId| format!("{i}");
        match t {
            Type::Bits {
                width,
                signed,
                four_state,
                view,
            } => {
                let mut s = format!(
                    "bits<{width},{},{}>",
                    if *signed { "s" } else { "u" },
                    if *four_state { "4s" } else { "2s" }
                );
                match view {
                    None => {}
                    Some(PackedView::Struct(fs)) | Some(PackedView::Union(fs)) => {
                        let k = if matches!(view, Some(PackedView::Struct(_))) {
                            "struct"
                        } else {
                            "union"
                        };
                        let _ = write!(s, " {k}{{");
                        for (i, f) in fs.iter().enumerate() {
                            if i > 0 {
                                s.push_str(", ");
                            }
                            let _ = write!(s, "{}:{}@{}", f.name, f.ty, f.lsb);
                        }
                        s.push('}');
                    }
                    Some(PackedView::Array { range, elem }) => {
                        let _ = write!(s, " array[{}:{}]of {}", range.left, range.right, elem);
                    }
                }
                s
            }
            Type::Real(k) => match k {
                RealKind::Real => "real".into(),
                RealKind::ShortReal => "shortreal".into(),
                RealKind::RealTime => "realtime".into(),
            },
            Type::String => "string".into(),
            Type::Chandle => "chandle".into(),
            Type::Event => "event".into(),
            Type::Unpacked { elem, range } => {
                format!("unpacked<{},[{}:{}]>", id(elem), range.left, range.right)
            }
            Type::Dynamic { elem } => format!("dynamic<{}>", id(elem)),
            Type::Queue { elem, bound } => match bound {
                Some(b) => format!("queue<{},{b}>", id(elem)),
                None => format!("queue<{}>", id(elem)),
            },
            Type::Assoc { elem, key } => match key {
                Some(k) => format!("assoc<{},{}>", id(elem), id(k)),
                None => format!("assoc<{},*>", id(elem)),
            },
            Type::Struct { fields } | Type::Union { fields } => {
                let k = if matches!(t, Type::Struct { .. }) {
                    "struct"
                } else {
                    "union"
                };
                let fs: Vec<String> = fields.iter().map(|(n, t)| format!("{n}:{t}")).collect();
                format!("{k}{{{}}}", fs.join(", "))
            }
            Type::Class(c) => format!("class<{c}>"),
            Type::Enum { base, items } => {
                let its: Vec<String> = items
                    .iter()
                    .map(|(n, c)| format!("{n}={}", cbits(c)))
                    .collect();
                format!("enum<{}>{{{}}}", id(base), its.join(", "))
            }
            Type::Void => "void".into(),
            Type::Null => "null".into(),
        }
    }

    fn design(&mut self) {
        let d = self.d;
        let _ = writeln!(
            self.out,
            "design timescale={}/{}",
            unit(d.timescale.unit),
            unit(d.timescale.precision)
        );
        for (i, t) in d.types.iter_enumerated() {
            let s = format!("  {i} = {}\n", self.ty(t));
            self.w(&s);
        }
        for (i, p) in d.packages.iter_enumerated() {
            let _ = writeln!(self.out, "{i} {} package", p.name);
            self.vars(&p.vars);
            self.funcs(&p.funcs);
            for (b, body) in p.bodies.iter_enumerated() {
                self.body(b, body);
            }
        }
        for (i, c) in d.classes.iter_enumerated() {
            self.class(i, c);
        }
        for (i, df) in d.defs.iter_enumerated() {
            self.def(i, df);
        }
        for (i, inst) in d.insts.iter_enumerated() {
            let parent = inst.parent.map_or("-".to_string(), |p| p.to_string());
            let ch: Vec<String> = inst.children.iter().map(|c| c.to_string()).collect();
            let _ = writeln!(
                self.out,
                "{i} {} : {} parent={parent} children=[{}]",
                inst.name,
                inst.def,
                ch.join(",")
            );
            for pb in &inst.ports {
                match pb {
                    PortBinding::Connect { port, conn } => {
                        let _ = writeln!(self.out, "  port {port} connect {conn}");
                    }
                    PortBinding::Alias { port, target } => {
                        let _ = writeln!(
                            self.out,
                            "  port {port} alias {}.{}",
                            hier(&target.path),
                            target.var
                        );
                    }
                    PortBinding::Unconnected { port } => {
                        let _ = writeln!(self.out, "  port {port} unconnected");
                    }
                }
            }
        }
        let tops: Vec<String> = d.tops.iter().map(|t| t.to_string()).collect();
        let _ = writeln!(self.out, "tops [{}]", tops.join(","));
    }

    fn vars(&mut self, vars: &IndexVec<VarId, Var>) {
        for (i, v) in vars.iter_enumerated() {
            let kind = match &v.kind {
                VarKind::Port { dir } => format!("port({})", dir_name(*dir)),
                VarKind::Net { kind, resolution } => {
                    format!("net({kind:?},{})", res_name(*resolution))
                }
                VarKind::Variable { lifetime } => match lifetime {
                    Lifetime::Static => "var(static)".to_string(),
                    Lifetime::Automatic => "var(automatic)".to_string(),
                },
                VarKind::Param { value } => format!("param({})", self.konst(value)),
            };
            let init = v.init.map_or(String::new(), |b| format!(" init={b}"));
            let _ = writeln!(self.out, "  {i} {} : {} {kind}{init}", v.name, v.ty);
        }
    }

    fn funcs(&mut self, funcs: &IndexVec<FuncId, Func>) {
        for (i, f) in funcs.iter_enumerated() {
            let k = match f.kind {
                FuncKind::Function => "function",
                FuncKind::Task => "task",
            };
            let _ = writeln!(
                self.out,
                "  {i} {k} {} -> {} body={}",
                f.name, f.ret, f.body
            );
        }
    }

    fn class(&mut self, id: ClassId, c: &Class) {
        let base = c.base.map_or(String::new(), |b| format!(" extends {b}"));
        let _ = writeln!(self.out, "{id} {} class{base}", c.name);
        for (i, (n, t)) in c.fields.iter().enumerate() {
            let _ = writeln!(self.out, "  field#{i} {n} : {t}");
        }
        for (i, (n, t)) in c.statics.iter().enumerate() {
            let _ = writeln!(self.out, "  static#{i} {n} : {t}");
        }
        for (i, b) in &c.static_inits {
            let _ = writeln!(self.out, "  static#{i} init={b}");
        }
        if let Some(k) = c.ctor {
            let _ = writeln!(self.out, "  ctor {k}");
        }
        for (i, (k, f)) in c.vtable.iter().enumerate() {
            let _ = writeln!(self.out, "  vslot#{i} = {k}::{f}");
        }
        self.funcs(&c.funcs);
        for (b, body) in c.bodies.iter_enumerated() {
            self.body(b, body);
        }
    }

    fn def(&mut self, id: DefId, df: &Definition) {
        let k = match df.kind {
            DefKind::Module => "module",
            DefKind::Interface => "interface",
            DefKind::Program => "program",
        };
        let _ = writeln!(
            self.out,
            "{id} {} {k} unit={} prec={}{}",
            df.name,
            unit(df.time_unit),
            unit(df.time_precision),
            if df.four_state { "" } else { " two-state" }
        );
        self.vars(&df.vars);
        for (i, p) in df.procs.iter_enumerated() {
            let sens = match &p.sens {
                Sensitivity::Explicit(e) => format!("explicit({})", self.event(e)),
                Sensitivity::Implicit => "implicit".to_string(),
                Sensitivity::None => "none".to_string(),
            };
            let _ = writeln!(self.out, "  {i} {:?} sens={sens} body={}", p.kind, p.body);
        }
        self.funcs(&df.funcs);
        for (b, body) in df.bodies.iter_enumerated() {
            self.body(b, body);
        }
    }

    fn event(&self, e: &EventExpr) -> String {
        let ts: Vec<String> = e
            .terms
            .iter()
            .map(|t| {
                let edge = match t.edge {
                    Edge::Change => "change",
                    Edge::Pos => "posedge",
                    Edge::Neg => "negedge",
                    Edge::Event => "event",
                };
                let iff = t.iff.map_or(String::new(), |b| format!(" iff {b}"));
                format!("{edge} {}{iff}", self.place(&t.place))
            })
            .collect();
        ts.join(" or ")
    }

    fn place(&self, p: &Place) -> String {
        match p {
            Place::Var(v) => format!("{v}"),
            Place::Local(l) => format!("{l}"),
            Place::Hier(h, v) => format!("{}.{v}", hier(h)),
            Place::Pkg(pk, v) => format!("{pk}.{v}"),
            Place::ClassField(h, f) => format!("{h}->{f}"),
            Place::ClassStatic(c, i) => format!("{c}::static{i}"),
            Place::Index(b, i) => format!("{}[{i}]", self.place(b)),
            Place::Slice(b, i, w, dir) => {
                let d = match dir {
                    SliceDir::Fixed => "..",
                    SliceDir::Up => "+:",
                    SliceDir::Down => "-:",
                };
                format!("{}[{i} {d} {w}]", self.place(b))
            }
            Place::Field(b, f) => format!("{}.#{f}", self.place(b)),
            Place::Concat(ps) => {
                let s: Vec<String> = ps.iter().map(|p| self.place(p)).collect();
                format!("{{{}}}", s.join(", "))
            }
        }
    }

    fn konst(&self, c: &Const) -> String {
        match c {
            Const::Bits(b) => cbits(b),
            Const::Real(r) => format!("real({r:?})"),
            Const::Str(s) => format!("{s:?}"),
            Const::Null => "null".into(),
            Const::Aggregate(v) => {
                let s: Vec<String> = v.iter().map(|c| self.konst(c)).collect();
                format!("agg[{}]", s.join(", "))
            }
        }
    }

    fn args(&self, args: &[Arg]) -> String {
        let s: Vec<String> = args
            .iter()
            .map(|a| match a {
                Arg::Val(v) => format!("{v}"),
                Arg::Place(p) => format!("&{}", self.place(p)),
            })
            .collect();
        s.join(", ")
    }

    fn vals(&self, vs: &[ValueId]) -> String {
        let s: Vec<String> = vs.iter().map(|v| v.to_string()).collect();
        s.join(", ")
    }

    fn op(&self, op: &Op) -> String {
        match op {
            Op::Read(p) => format!("read {}", self.place(p)),
            Op::Write { place, value, kind } => {
                let k = match kind {
                    WriteKind::Blocking => "blocking".to_string(),
                    WriteKind::NonBlocking { delay: None } => "nba".to_string(),
                    WriteKind::NonBlocking { delay: Some(d) } => format!("nba #{d}"),
                    WriteKind::Force => "force".to_string(),
                    WriteKind::Release => "release".to_string(),
                    WriteKind::ProcAssign => "procassign".to_string(),
                    WriteKind::ProcDeassign => "procdeassign".to_string(),
                };
                format!("write[{k}] {}, {value}", self.place(place))
            }
            Op::Const(c) => format!("const {}", self.konst(c)),
            Op::Un(o, a) => format!("{} {a}", o.name()),
            Op::Bin(o, a, b) => format!("{} {a}, {b}", o.name()),
            Op::Inside(v, items) => {
                let s: Vec<String> = items
                    .iter()
                    .map(|i| match i {
                        InsideItem::Value(x) => x.to_string(),
                        InsideItem::Range(a, b) => format!("[{a}:{b}]"),
                    })
                    .collect();
                format!("inside {v}, {{{}}}", s.join(", "))
            }
            Op::Concat(vs) => format!("concat {}", self.vals(vs)),
            Op::Replicate(v, n) => format!("replicate {v}, {n}"),
            Op::Extract { value, lsb, width } => format!("extract {value}, {lsb}, {width}"),
            Op::ZExt(a) => format!("zext {a}"),
            Op::SExt(a) => format!("sext {a}"),
            Op::Trunc(a) => format!("trunc {a}"),
            Op::Cast(a) => format!("cast {a}"),
            Op::Mux(c, a, b) => format!("mux {c}, {a}, {b}"),
            Op::RealBin(o, a, b) => format!("real.{o:?} {a}, {b}").to_lowercase(),
            Op::RealUn(o, a) => format!("real.{o:?} {a}").to_lowercase(),
            Op::IntToReal(a) => format!("inttoreal {a}"),
            Op::RealToInt(a) => format!("realtoint {a}"),
            Op::BitsToReal(a) => format!("bitstoreal {a}"),
            Op::RealToBits(a) => format!("realtobits {a}"),
            Op::BitsToShort(a) => format!("bitstoshortreal {a}"),
            Op::ShortToBits(a) => format!("shortrealtobits {a}"),
            Op::Str(o, vs) => format!("str.{o:?} {}", self.vals(vs)).to_lowercase(),
            Op::Agg {
                op,
                target,
                args,
                with,
            } => {
                let w = with.map_or(String::new(), |b| format!(" with {b}"));
                format!(
                    "agg.{op:?} {}, [{}]{w}",
                    self.place(target),
                    self.vals(args)
                )
                .to_lowercase()
            }
            Op::Build(items) => {
                let v: Vec<String> = items
                    .iter()
                    .map(|(v, sp)| {
                        if *sp {
                            format!("...{v}")
                        } else {
                            v.to_string()
                        }
                    })
                    .collect();
                format!("build [{}]", v.join(", "))
            }
            Op::New { ty, args } => format!("new {ty}, [{}]", self.vals(args)),
            Op::HandleEq { a, b, ne } => {
                format!("handle.{} {a}, {b}", if *ne { "ne" } else { "eq" })
            }
            Op::InstanceOf(a, c) => format!("instanceof {a}, {c}"),
            Op::DownCast(a, c) => format!("downcast {a}, {c}"),
            Op::Call { callee, args } => {
                let c = match callee {
                    Callee::Func(f) => format!("{f}"),
                    Callee::Pkg(p, f) => format!("{p}.{f}"),
                    Callee::Hier(h, f) => format!("{}.{f}", hier(h)),
                    Callee::Method(v, c, f) => format!("{v}.{c}::{f}"),
                    Callee::Virtual(v, s) => format!("{v}.virtual#{s}"),
                    Callee::Static(c, f) => format!("{c}::{f}"),
                };
                format!("call {c}({})", self.args(args))
            }
            Op::SysCall(f, args) => format!("syscall {}({})", self.sysfn(f), self.args(args)),
            Op::DpiCall { import, args } => format!("dpicall {import}({})", self.args(args)),
            Op::Dpi(i, vs) => format!("dpi {i}({})", self.vals(vs)),
            Op::Trigger(p) => format!("trigger {}", self.place(p)),
            Op::NbTrigger(p) => format!("nbtrigger {}", self.place(p)),
            Op::Triggered(p) => format!("triggered {}", self.place(p)),
            Op::Disable(t) => format!("disable {t:?}"),
            Op::ScopeLeave(s) => format!("scope.leave {s}"),
        }
    }

    fn sysfn(&self, f: &SysFn) -> String {
        match f {
            SysFn::Display { kind, fmt, fd } => {
                format!("{}{kind:?}({fmt:?})", if *fd { "f" } else { "" }).to_lowercase()
            }
            SysFn::SFormatF { fmt } => format!("sformatf({fmt:?})"),
            SysFn::RngEnsure => "rng_ensure".into(),
            SysFn::RngSeed => "rng_seed".into(),
            SysFn::RngSet => "rng_set".into(),
            SysFn::ProcRandstate => "proc_randstate".into(),
            SysFn::ProcSetRandstate => "proc_set_randstate".into(),
            SysFn::ProcSrandom => "proc_srandom".into(),
            SysFn::RandSolve { class } => format!("rand_solve({})", class.len()),
            SysFn::RandPack => "rand_pack".into(),
            SysFn::StreamStr => "stream_str".into(),
            SysFn::ArrEq => "arr_eq".into(),
            SysFn::ObjCopy => "obj_copy".into(),
            SysFn::ObjId => "obj_id".into(),
            SysFn::StreamPack { slice } => format!("stream_pack({slice})"),
            SysFn::StreamReorder { slice } => format!("stream_reorder({slice})"),
            SysFn::StreamTake { off, w } => format!("stream_take({off}, {w})"),
            SysFn::StreamArrN { off, w } => format!("stream_arr_n({off}, {w})"),
            SysFn::StreamSkip { off } => format!("stream_skip({off})"),
            SysFn::StreamArr { off, w, dims } => format!("stream_arr({off}, {w}, {dims:?})"),
            SysFn::RandOut(k) => format!("rand_out({k:?})"),
            SysFn::RandMode { set } => format!("rand_mode({set})"),
            SysFn::Finish { level } => format!("finish({level})"),
            SysFn::Stop { level } => format!("stop({level})"),
            SysFn::Severity { sev, fmt } => format!("{sev:?}({fmt:?})").to_lowercase(),
            SysFn::WriteMem { hex } => format!("writemem{}", if *hex { "h" } else { "b" }),
            SysFn::MonitorOn => "monitoron".into(),
            SysFn::MonitorOff => "monitoroff".into(),
            SysFn::Fgets => "fgets".into(),
            SysFn::Fread => "fread".into(),
            SysFn::Fscanf { fmt } => format!("fscanf {fmt:?}"),
            SysFn::Sscanf { fmt } => format!("sscanf {fmt:?}"),
            SysFn::ReadMem { hex, .. } => format!("readmem{}", if *hex { "h" } else { "b" }),
            SysFn::ValuePlusargs { fmt } => format!("value_plusargs({fmt:?})"),
            SysFn::DumpFile => "dumpfile".to_string(),
            SysFn::DumpVars {
                trace,
                lrm,
                targets,
            } => {
                format!("dumpvars(trace={trace}, lrm={lrm}, {targets:?})")
            }
            SysFn::DumpCtl(op) => format!("dumpctl({op:?})"),
            SysFn::DumpPorts { targets, file, .. } => format!("dumpports({targets:?}, {file})"),
            SysFn::DumpPortsCtl { op, file } => format!("dumpportsctl({op:?}, {file})"),
            SysFn::Ignored(n) => format!("ignored({n})"),
            other => format!("{other:?}").to_lowercase(),
        }
    }

    fn term(&self, t: &Terminator) -> String {
        match t {
            Terminator::Jump(b) => format!("jump {b}"),
            Terminator::Branch {
                cond,
                then_,
                else_,
                x_is,
            } => format!(
                "br {cond}, {then_}, {else_}{}",
                match x_is {
                    XBranch::Else => "",
                    XBranch::Then => " xthen",
                }
            ),
            Terminator::Switch {
                value,
                cases,
                default,
                mode,
                check,
            } => {
                let cs: Vec<String> = cases
                    .iter()
                    .map(|(l, b)| {
                        let its: Vec<String> = l
                            .items
                            .iter()
                            .map(|i| match i {
                                CaseItem::Value(v) => v.to_string(),
                                CaseItem::Range(a, b) => format!("[{a}:{b}]"),
                            })
                            .collect();
                        format!("{} => {b}", its.join("|"))
                    })
                    .collect();
                format!(
                    "switch[{mode:?},{check:?}] {value} {{{}; default => {default}}}",
                    cs.join("; ")
                )
            }
            Terminator::Return(None) => "return".into(),
            Terminator::Return(Some(v)) => format!("return {v}"),
            Terminator::Delay { amount, resume } => format!("delay {amount} -> {resume}"),
            Terminator::Wait { event, resume } => {
                format!("wait [{}] -> {resume}", self.event(event))
            }
            Terminator::WaitCond { cond_body, resume } => {
                format!("waitcond {cond_body} -> {resume}")
            }
            Terminator::WaitFork { resume } => format!("waitfork -> {resume}"),
            Terminator::Fork {
                branches,
                join,
                resume,
            } => {
                let bs: Vec<String> = branches.iter().map(|b| b.to_string()).collect();
                format!("fork[{join:?}] [{}] -> {resume}", bs.join(", "))
            }
            Terminator::Disable(t) => format!("disable {t:?}"),
            Terminator::ScopeEnter { scope, body, exit } => {
                format!("scope.enter {scope} -> {body}, exit {exit}")
            }
            Terminator::Finish(k) => format!("finish {k:?}"),
            Terminator::Assert {
                kind,
                cond,
                pass,
                fail,
            } => format!("assert[{kind:?}] {cond}, {pass}, {fail}"),
            Terminator::Unreachable => "unreachable".into(),
        }
    }

    fn body(&mut self, id: BodyId, b: &Body) {
        let _ = writeln!(self.out, "  {id}: entry={}", b.entry);
        for (l, loc) in b.locals.iter_enumerated() {
            let dir = loc
                .dir
                .map_or(String::new(), |d| format!(" {d:?}").to_lowercase());
            let _ = writeln!(self.out, "    {l} {} : {}{dir}", loc.name, loc.ty);
        }
        if !b.params.is_empty() {
            let ps: Vec<String> = b.params.iter().map(|p| p.to_string()).collect();
            let _ = writeln!(self.out, "    params [{}]", ps.join(", "));
        }
        for (bi, blk) in b.blocks.iter_enumerated() {
            let _ = writeln!(self.out, "    {bi}:");
            for &v in &blk.ops {
                let vd = &b.values[v];
                let s = self.op(&vd.op);
                if matches!(vd.op, Op::Write { .. }) {
                    let _ = writeln!(self.out, "      {s}");
                } else {
                    let _ = writeln!(self.out, "      {v} : {} = {s}", vd.ty);
                }
            }
            let t = self.term(&blk.term);
            let _ = writeln!(self.out, "      {t}");
        }
    }
}

use crate::index::IndexVec;

fn unit(u: TimeUnit) -> String {
    match u.0 {
        0 => "1s".into(),
        -3 => "1ms".into(),
        -6 => "1us".into(),
        -9 => "1ns".into(),
        -12 => "1ps".into(),
        -15 => "1fs".into(),
        n => format!("1e{n}s"),
    }
}

fn dir_name(d: PortDir) -> &'static str {
    match d {
        PortDir::Input => "input",
        PortDir::Output => "output",
        PortDir::Inout => "inout",
        PortDir::Ref => "ref",
    }
}

fn res_name(r: Resolution) -> String {
    match r {
        Resolution::User(f) => format!("user({f})"),
        o => format!("{o:?}").to_lowercase(),
    }
}
