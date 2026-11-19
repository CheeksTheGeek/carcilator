// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! System tasks and functions, `$finish`, and the postponed region (`$strobe`, `$monitor`).

use crate::bitvec::{Bit, BitVec};
use crate::display::{FmtArg, pattern_text, render};
use crate::interp::*;
use crate::value::*;
use carc_ir::*;
use carcilator_rt::context::FileLine;
use carcilator_rt::native::strength;
use std::io::{Read, Seek, Write};
use std::rc::Rc;

impl<'d> Interp<'d> {
    pub(crate) fn fileline(&self, loc: SrcLoc) -> (String, i32) {
        (self.d.files.file_name(loc).to_string(), loc.line as i32)
    }

    /// `$finish` in a fork branch (Verilator `AstFinishFork`): the branch ends at once, without
    /// its `done()`, so the joining parent is never resumed (`t_fork_finish`).
    pub(crate) fn finish_in_fork(&mut self, tid: usize, fr: &Frame<'d>) {
        if fr.fork_resume.is_some()
            && self.meta[tid].group.is_some()
            && std::env::var_os("CARC_NO_FORK_FINISH").is_none()
        {
            self.meta[tid].finished_in_fork = true;
        }
    }

    pub(crate) fn do_finish(&mut self, loc: SrcLoc, _level: u8, stop: bool) {
        let (f, l) = self.fileline(loc);
        if stop {
            self.stop_run(&f, l, "Verilog $stop");
        } else {
            self.ctx.finish(FileLine::new(&f, l));
            self.finish.get_or_insert(ExitStatus::Finish);
        }
    }

    /// `$stop` / `$fatal`: report and end the run. (`Context::stop` would exit or panic.)
    fn stop_run(&mut self, f: &str, l: i32, msg: &str) {
        // `$fatal(0)` (IEEE 1800-2023 20.10, 20.2): the termination prints nothing
        if !self.ctx.finish_quiet {
            self.ctx
                .print_warn_error("%Error", FileLine::new(f, l), msg);
            self.ctx.print(b"Aborting...\n");
        }
        self.ctx.got_error = true;
        self.ctx.got_finish = true;
        self.finish = Some(ExitStatus::Stop);
    }

    pub(crate) fn scope_names(&self, inst: InstId) -> (String, String) {
        let mut parts = Vec::new();
        let mut cur = Some(inst);
        while let Some(i) = cur {
            parts.push(self.d.insts[i].name.to_string());
            cur = self.d.insts[i].parent;
        }
        parts.reverse();
        if let Some(n) = self.opts.top_name.as_ref().filter(|n| !n.is_empty()) {
            parts.insert(0, n.clone());
        }
        // `%m` prints the instance path alone (the reference prints no separate module name).
        (String::new(), parts.join("."))
    }

    fn unit_of(&self, inst: InstId) -> i32 {
        i32::from(self.d.defs[self.d.insts[inst].def].time_unit.0)
    }

    fn fmt_args(&self, fr: &Frame<'d>, ids: &[ValueId]) -> Vec<FmtArg> {
        ids.iter()
            .map(|v| FmtArg {
                text: match &fr.vals[v.index()] {
                    val @ (Value::Array(_) | Value::Map(_)) => pattern_text(
                        &self.ctx,
                        &self.d.types,
                        val,
                        fr.body.values[*v].ty,
                        self.d.lrm_pattern,
                    )
                    .map(String::into_bytes),
                    _ => None,
                },
                ptext: match &fr.vals[v.index()] {
                    val @ Value::Bits(_)
                        if self.d.lrm_pattern
                            && matches!(
                                self.d.types.get(fr.body.values[*v].ty),
                                carc_ir::Type::Bits {
                                    view: Some(carc_ir::types::PackedView::Struct(_)),
                                    ..
                                }
                            ) =>
                    {
                        pattern_text(&self.ctx, &self.d.types, val, fr.body.values[*v].ty, true)
                            .map(String::into_bytes)
                    }
                    _ => None,
                },
                value: fr.vals[v.index()].clone(),
                signed: self
                    .d
                    .types
                    .bits_info(fr.body.values[*v].ty)
                    .is_some_and(|i| i.signed),
            })
            .collect()
    }

    fn arg_vals(args: &[Arg]) -> Vec<ValueId> {
        args.iter()
            .filter_map(|a| match a {
                Arg::Val(v) => Some(*v),
                Arg::Place(_) => None,
            })
            .collect()
    }

    fn emit(&mut self, fd: Option<u32>, bytes: &[u8]) {
        let Some(fd) = fd else {
            self.ctx.print(bytes);
            return;
        };
        if fd & 0x8000_0000 != 0 {
            // LRM 21.3.1: bit 31 set is a file descriptor; `32'h8000_0001` stdout, `..._0002` stderr.
            match fd & 0x7fff_ffff {
                1 => self.ctx.print(bytes),
                2 => {
                    self.ctx.flush();
                    let _ = std::io::stderr().write_all(bytes);
                }
                n => {
                    if let Some(f) = self.files.get_mut(&n) {
                        let _ = f.write_all(bytes);
                    }
                }
            }
        } else {
            // a multichannel descriptor: channel 0 is stdout, bit `i` writes the file of channel `i`
            if fd & 1 != 0 {
                self.ctx.print(bytes);
            }
            for i in 1..31 {
                if fd & (1 << i) != 0
                    && let Some(f) = self.mcd[i].as_mut()
                {
                    let _ = f.write_all(bytes);
                }
            }
        }
    }

    pub(crate) fn exec_sys(
        &mut self,
        _tid: usize,
        fr: &Frame<'d>,
        vd: &ValueDef,
        f: &SysFn,
        args: &[Arg],
    ) -> Res<Value> {
        let types = &self.d.types;
        let ids = Self::arg_vals(args);
        let int_arg = |k: usize| -> Option<u64> {
            ids.get(k)
                .and_then(|v| fr.vals[v.index()].bits().ok())
                .and_then(BitVec::to_u64)
        };
        let (module, scope) = self.scope_names(fr.inst);
        let unit = self.unit_of(fr.inst);
        let (file, line) = self.fileline(vd.loc);
        let out_w = types.bits_info(vd.ty).map_or(32, |i| i.width);
        Ok(match f {
            SysFn::SwitchSolve { n, member, edges } => {
                let n = usize::from(*n);
                let bytes = |v: &BitVec| -> Vec<u8> {
                    (0..v.width() / 8)
                        .map(|i| {
                            (0..8).fold(0u8, |a, k| {
                                a | (u8::from(v.bit(i * 8 + k) == Bit::One) << k)
                            })
                        })
                        .collect()
                };
                let val = |k: usize| -> BitVec {
                    ids.get(k)
                        .and_then(|v| fr.vals[v.index()].bits().ok().cloned())
                        .unwrap_or_else(|| BitVec::zero(8))
                };
                let ext: Vec<Vec<u8>> = (0..n).map(|k| bytes(&val(k))).collect();
                let ctl: Vec<u8> = (n..ids.len())
                    .map(|k| match val(k).bit(0) {
                        Bit::Zero => strength::B0,
                        Bit::One => strength::B1,
                        Bit::X => strength::BX,
                        Bit::Z => strength::BZ,
                    })
                    .collect();
                let es: Vec<strength::SwEdge> = edges
                    .iter()
                    .map(|&(a, b, sense, resistive, c, directed)| strength::SwEdge {
                        a,
                        b,
                        sense,
                        resistive,
                        ctl: c,
                        directed,
                    })
                    .collect();
                let sigs = strength::switch_solve(&ext, &es, &ctl, usize::from(*member));
                let mut out = BitVec::zero(out_w);
                for (i, sg) in sigs.iter().enumerate() {
                    for k in 0..8u32 {
                        if sg >> k & 1 == 1 {
                            out.set_bit(i as u32 * 8 + k, Bit::One);
                        }
                    }
                }
                Value::Bits(out)
            }
            SysFn::StrValue => {
                let mut out = BitVec::zero(out_w);
                if let Some(v) = ids.first().and_then(|v| fr.vals[v.index()].bits().ok()) {
                    for i in 0..out_w.min(v.width() / 8) {
                        let sg = (0..8).fold(0u8, |a, k| {
                            a | (u8::from(v.bit(i * 8 + k) == Bit::One) << k)
                        });
                        out.set_bit(
                            i,
                            match strength::value(sg) {
                                strength::B0 => Bit::Zero,
                                strength::B1 => Bit::One,
                                strength::BX => Bit::X,
                                _ => Bit::Z,
                            },
                        );
                    }
                }
                Value::Bits(out)
            }
            SysFn::NetStrength { charge } => {
                let level = |s: Strength| match s {
                    Strength::HighZ => 0u8,
                    Strength::Weak => 3,
                    Strength::Pull => 5,
                    Strength::Strong => 6,
                    Strength::Supply => 7,
                };
                // `%v` of a net with several or unknown drivers: the strength of every bit from the
                // driver table (28.12; `carcilator_rt::native::strength`).
                let Some(Arg::Place(p)) = args.first() else {
                    return Ok(Value::Bits(BitVec::zero(out_w)));
                };
                let w = out_w / 8;
                let mut out = BitVec::zero(out_w);
                if let Some((
                    Loc {
                        root: Root::Cell(c),
                        ..
                    },
                    _,
                )) = self.resolve(&fr.env(), p)?
                {
                    let code = |b: Bit| match b {
                        Bit::Zero => strength::B0,
                        Bit::One => strength::B1,
                        Bit::X => strength::BX,
                        Bit::Z => strength::BZ,
                    };
                    let cell = &self.cells[c];
                    // a third argument is the value a `trireg` holds (a switch network's)
                    let held = ids.get(1).and_then(|v| fr.vals[v.index()].bits().ok());
                    let cur: Vec<u8> = match (held, &cell.value) {
                        (Some(b), _) | (None, Value::Bits(b)) => {
                            (0..w).map(|i| code(b.bit(i))).collect()
                        }
                        _ => vec![strength::BZ; w as usize],
                    };
                    let sigs: Vec<u8> = match &cell.net {
                        Some(n) if !n.drivers.is_empty() || n.resolution == Resolution::Trireg => {
                            let drv: Vec<(usize, Vec<u8>)> = n
                                .drivers
                                .iter()
                                .map(|(id, v)| (*id, (0..w).map(|i| code(v.bit(i))).collect()))
                                .collect();
                            let st: Vec<(usize, u8, u8)> = self
                                .strengths
                                .iter()
                                .map(|(k, d)| (*k, level(d.zero), level(d.one)))
                                .collect();
                            strength::net_strengths(
                                crate::sched::res_code(n.resolution, n.two_state),
                                w as usize,
                                &drv,
                                &st,
                                &cur,
                                *charge,
                            )
                        }
                        _ => cur.iter().map(|c| strength::driver_sig(*c, 6, 6)).collect(),
                    };
                    for (i, sg) in sigs.iter().enumerate() {
                        for k in 0..8u32 {
                            if sg >> k & 1 == 1 {
                                out.set_bit(i as u32 * 8 + k, Bit::One);
                            }
                        }
                    }
                }
                Value::Bits(out)
            }
            SysFn::Display { kind, fmt, fd } => {
                let (fdv, rest) = if *fd {
                    (int_arg(0).map(|x| x as u32), &ids[1.min(ids.len())..])
                } else {
                    (None, &ids[..])
                };
                match kind {
                    DisplayKind::Display | DisplayKind::Write => {
                        let a = self.fmt_args(fr, rest);
                        let mut b = render(&self.ctx, fmt, &a, unit, &module, &scope);
                        if *kind == DisplayKind::Display {
                            b.push(b'\n');
                        }
                        self.emit(fdv, &b);
                    }
                    DisplayKind::Strobe | DisplayKind::Monitor => {
                        let p = Postponed {
                            fmt: fmt.clone(),
                            args: rest.to_vec(),
                            frame: Self::snapshot(fr),
                            fd: fdv,
                            last: None,
                        };
                        if *kind == DisplayKind::Strobe {
                            self.strobes.push(p);
                        } else {
                            self.monitor = Some(p);
                        }
                    }
                }
                Value::Void
            }
            SysFn::SFormatF { fmt } => {
                let a = self.fmt_args(fr, &ids);
                Value::Str(render(&self.ctx, fmt, &a, unit, &module, &scope))
            }
            SysFn::ProcSelf => {
                if self.meta[_tid].proc_obj.is_none() {
                    let cand = ids.first().map(|v| fr.vals[v.index()].clone());
                    if let Some(Value::Handle(Some(o))) = &cand {
                        o.fields.borrow_mut()[0] = Value::Bits(BitVec::from_u64(32, _tid as u64));
                    }
                    self.meta[_tid].proc_obj = cand;
                }
                self.meta[_tid]
                    .proc_obj
                    .clone()
                    .unwrap_or(Value::Handle(None))
            }
            SysFn::ProgExit => {
                if let Some(pi) = self.meta[_tid].prog_inst {
                    for t in 1..self.meta.len() {
                        if self.meta[t].prog_inst == Some(pi) && self.meta[t].alive {
                            self.kill(t);
                        }
                    }
                }
                Value::Void
            }
            SysFn::ProcSuspend | SysFn::ProcResume => {
                let Some(Value::Handle(Some(o))) = ids.first().map(|v| &fr.vals[v.index()]) else {
                    return Err("null object dereference".into());
                };
                let t = match &o.fields.borrow()[0] {
                    Value::Bits(b) => b.to_u64().unwrap_or(0) as usize,
                    _ => 0,
                };
                if t > 0 && self.meta[t].alive {
                    if *f == SysFn::ProcSuspend {
                        self.meta[t].suspended = true;
                    } else if std::mem::take(&mut self.meta[t].suspended)
                        && std::mem::take(&mut self.meta[t].susp_pending)
                    {
                        self.wake(t);
                    }
                }
                Value::Void
            }
            SysFn::ProcStatus | SysFn::ProcKill => {
                let Some(Value::Handle(Some(o))) = ids.first().map(|v| &fr.vals[v.index()]) else {
                    return Err("null object dereference".into());
                };
                let t = match &o.fields.borrow()[0] {
                    Value::Bits(b) => b.to_u64().unwrap_or(0) as usize,
                    _ => 0,
                };
                if *f == SysFn::ProcKill {
                    if t != _tid && self.meta[t].alive {
                        self.kill(t);
                    }
                    Value::Void
                } else {
                    let m = &self.meta[t];
                    let st = if m.killed {
                        4
                    } else if !m.alive {
                        0
                    } else if m.suspended {
                        3
                    } else if t == _tid {
                        1
                    } else {
                        2
                    };
                    Value::u(out_w, st)
                }
            }
            SysFn::Cov { op, text } => {
                let a: Vec<u128> = ids
                    .iter()
                    .map(|v| {
                        fr.vals[v.index()].bits().map_or(0, |b| {
                            carcilator_rt::cov::limbs_u128(b.val_plane(), b.unk_plane())
                        })
                    })
                    .collect();
                // Only the per-instance FSM points need the instance (`%m`) path.
                let scope = if *op == carcilator_rt::covpts::op::PT_FSM {
                    self.scope_names(fr.inst).1
                } else {
                    String::new()
                };
                match self.ctx.cov.exec_at(*op, text, &a, &scope) {
                    carcilator_rt::cov::Ret::Void => Value::Void,
                    carcilator_rt::cov::Ret::Int(n) => Value::u(out_w, n),
                    carcilator_rt::cov::Ret::Real(r) => Value::Real(r),
                    carcilator_rt::cov::Ret::Str(s) => Value::Str(s.into_bytes()),
                }
            }
            SysFn::Time | SysFn::STime => {
                let f = self.tfactor(fr.inst).max(1);
                Value::u(out_w, (self.ctx.time + f / 2) / f)
            }
            SysFn::RealTime => {
                Value::Real(self.ctx.time as f64 / self.tfactor(fr.inst).max(1) as f64)
            }
            // `$urandom(seed)` (18.13.1): the same seed always gives the same value
            SysFn::Urandom if int_arg(0).is_some() => Value::u(
                out_w,
                u64::from(self.ctx.urandom_seeded_ii(int_arg(0).unwrap_or(0) as u32)),
            ),
            // `$random(seed)` (18.13.2): the seed variable is inout. Its value seeds the draw and
            // the next seed is stored back (`VL_RANDOM_SEEDED_II`), so a testbench that reseeds
            // the thread stream elsewhere still sees a sequence of distinct values.
            SysFn::Random if matches!(args.first(), Some(Arg::Place(_))) => {
                let Some(Arg::Place(p)) = args.first() else {
                    unreachable!()
                };
                match self.resolve(&fr.env(), p)? {
                    Some((loc, pty)) => {
                        let mut seed = match self.get_loc(&loc) {
                            Value::Bits(b) => b.low_u64() as u32,
                            _ => 0,
                        };
                        let r = self.ctx.random_seeded_ii(&mut seed);
                        let v = self
                            .coerce_pty(pty, Value::Bits(BitVec::from_u64(32, u64::from(seed))));
                        self.store(&loc, pty, v, None);
                        Value::u(out_w, u64::from(r))
                    }
                    None => Value::u(out_w, u64::from(self.ctx.random_i())),
                }
            }
            SysFn::Random | SysFn::Urandom => Value::u(out_w, u64::from(self.ctx.random_i())),
            SysFn::RngEnsure | SysFn::RngSet => {
                let bytes = |k: usize| match ids.get(k).map(|v| &fr.vals[v.index()]) {
                    Some(Value::Str(b)) => b.clone(),
                    _ => Vec::new(),
                };
                Value::Str(if *f == SysFn::RngEnsure && ids.is_empty() {
                    // `new`: the object's RNG, seeded now from the creating process (18.14.3).
                    self.ctx.rng_new()
                } else if *f == SysFn::RngEnsure {
                    self.ctx.rng_ensure(&bytes(0))
                } else {
                    self.ctx.rng_set(&bytes(0), &bytes(1))
                })
            }
            SysFn::StreamPack { slice } => {
                let mut out = carcilator_rt::stream::new();
                for v in &ids {
                    stream_flatten(&fr.vals[v.index()], &mut out);
                }
                Value::Str(carcilator_rt::stream::reorder(&out, *slice))
            }
            SysFn::StreamReorder { slice } => {
                let s = match ids.first().map(|v| &fr.vals[v.index()]) {
                    Some(Value::Str(b)) => b.clone(),
                    _ => carcilator_rt::stream::new(),
                };
                Value::Str(carcilator_rt::stream::reorder(&s, *slice))
            }
            SysFn::StreamTake { off, w } => {
                let s = match ids.first().map(|v| &fr.vals[v.index()]) {
                    Some(Value::Str(b)) => b.clone(),
                    _ => carcilator_rt::stream::new(),
                };
                let words = carcilator_rt::stream::take(&s, u64::from(*off), *w);
                Value::Bits(BitVec::from_planes(*w, &words, &[]))
            }
            SysFn::StreamArr { off, w, dims } => {
                let s = match ids.first().map(|v| &fr.vals[v.index()]) {
                    Some(Value::Str(b)) => b.clone(),
                    _ => carcilator_rt::stream::new(),
                };
                nest_value(
                    &carcilator_rt::stream::nest(&s, u64::from(*off), *w, dims),
                    *w,
                )
            }
            SysFn::StreamArrN { off, w } => {
                let s = match ids.first().map(|v| &fr.vals[v.index()]) {
                    Some(Value::Str(b)) => b.clone(),
                    _ => carcilator_rt::stream::new(),
                };
                let n = match ids.get(1).map(|v| &fr.vals[v.index()]) {
                    Some(Value::Bits(b)) => b.low_u64(),
                    _ => 0,
                };
                nest_value(
                    &carcilator_rt::stream::array_n(&s, u64::from(*off), *w, n),
                    *w,
                )
            }
            SysFn::StreamSkip { off } => {
                let s = match ids.first().map(|v| &fr.vals[v.index()]) {
                    Some(Value::Str(b)) => b.clone(),
                    _ => carcilator_rt::stream::new(),
                };
                let n = match ids.get(1).map(|v| &fr.vals[v.index()]) {
                    Some(Value::Bits(b)) => b.low_u64(),
                    _ => 0,
                };
                Value::Str(carcilator_rt::stream::skip(&s, u64::from(*off) + n))
            }
            SysFn::ObjCopy => match ids.first().map(|v| &fr.vals[v.index()]) {
                Some(Value::Handle(Some(o))) => {
                    let fields = o.fields.borrow().clone();
                    Value::Handle(Some(Rc::new(Object {
                        class: o.class,
                        fields: Rc::new(std::cell::RefCell::new(fields)),
                        boxed: false,
                        refs: std::cell::Cell::new(0),
                    })))
                }
                _ => return Err("null object dereference".into()),
            },
            SysFn::ObjId => match ids.first().map(|v| &fr.vals[v.index()]) {
                Some(Value::Handle(Some(o))) => Value::u(out_w, Rc::as_ptr(o) as usize as u64),
                _ => Value::u(out_w, 0),
            },
            SysFn::ArrEq => {
                let eq = match (ids.first(), ids.get(1)) {
                    (Some(a), Some(b)) => fr.vals[a.index()] == fr.vals[b.index()],
                    _ => false,
                };
                Value::u(out_w, u64::from(eq))
            }
            SysFn::StreamStr => {
                let s = match ids.first().map(|v| &fr.vals[v.index()]) {
                    Some(Value::Str(b)) => b.clone(),
                    _ => carcilator_rt::stream::new(),
                };
                Value::Str(carcilator_rt::stream::to_bytes(&s))
            }
            SysFn::RandPack => {
                let mut out = Vec::new();
                for v in &ids {
                    match &fr.vals[v.index()] {
                        Value::Bits(b) => {
                            carcilator_rt::randomize::rand_pack_into(
                                &mut out,
                                b.val_plane(),
                                b.width(),
                            );
                        }
                        // an array: [len: u32][elements]
                        Value::Array(a) => {
                            out.extend_from_slice(&(a.len() as u32).to_le_bytes());
                            for e in a {
                                if let Value::Bits(b) = e {
                                    carcilator_rt::randomize::rand_pack_into(
                                        &mut out,
                                        b.val_plane(),
                                        b.width(),
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Value::Str(out)
            }
            SysFn::RandSolve { class } => {
                let bytes = |k: usize| match ids.get(k).map(|v| &fr.vals[v.index()]) {
                    Some(Value::Str(b)) => b.clone(),
                    _ => Vec::new(),
                };
                let inl = String::from_utf8_lossy(&bytes(3)).into_owned();
                Value::Str(self.ctx.rand_solve(
                    class,
                    &inl,
                    &bytes(0),
                    &bytes(1),
                    &bytes(2),
                    &bytes(4),
                ))
            }
            SysFn::RandOut(k) => {
                let out = match ids.first().map(|v| &fr.vals[v.index()]) {
                    Some(Value::Str(b)) => b.clone(),
                    _ => Vec::new(),
                };
                match k {
                    carc_ir::RandOut::Ok => Value::u(
                        out_w,
                        u64::from(carcilator_rt::randomize::rand_out_ok(&out)),
                    ),
                    carc_ir::RandOut::State(w) => {
                        Value::Str(carcilator_rt::randomize::rand_out_state(&out, *w))
                    }
                    carc_ir::RandOut::Arr { idx, w } => Value::Array(
                        carcilator_rt::randomize::rand_out_arr(&out, *idx as usize, *w)
                            .iter()
                            .map(|e| Value::Bits(BitVec::from_planes(*w, e, &[])))
                            .collect(),
                    ),
                    carc_ir::RandOut::Val { off, w } => {
                        let words = carcilator_rt::randomize::rand_out_val(&out, *off as usize, *w);
                        Value::Bits(BitVec::from_planes(*w, &words, &[]))
                    }
                }
            }
            SysFn::RandMode { set } => {
                let st = match ids.first().map(|v| &fr.vals[v.index()]) {
                    Some(Value::Str(b)) => b.clone(),
                    _ => Vec::new(),
                };
                let idx = int_arg(1).unwrap_or(0) as usize;
                if *set {
                    let on = int_arg(2).unwrap_or(0) != 0;
                    Value::Str(carcilator_rt::randomize::rand_mode_set(&st, idx, on))
                } else {
                    Value::u(
                        out_w,
                        u64::from(carcilator_rt::randomize::rand_mode_get(&st, idx)),
                    )
                }
            }
            SysFn::ProcRandstate => Value::Str(self.ctx.proc_randstate()),
            SysFn::ProcSetRandstate => {
                if let Some(Value::Str(b)) = ids.get(1).map(|v| &fr.vals[v.index()]) {
                    self.ctx.proc_set_randstate(&b.clone());
                }
                Value::Void
            }
            SysFn::ProcSrandom => {
                self.ctx.proc_srandom(int_arg(1).unwrap_or(0) as u32 as i32);
                Value::Void
            }
            SysFn::RngSeed => Value::Str(carcilator_rt::Context::rng_seed(int_arg(0).unwrap_or(0)
                as u32
                as i32)),
            SysFn::RandReset {
                scope,
                salt,
                assign,
            } => {
                let hash = carcilator_rt::rand::murmur64_hash(scope);
                let words = self.ctx.scoped_rand_bits(out_w, hash, *salt, *assign);
                Value::Bits(BitVec::from_planes(out_w, &words, &[]))
            }
            SysFn::UrandomRange => {
                let hi = int_arg(0).unwrap_or(0) as u32;
                let lo = int_arg(1).unwrap_or(0) as u32;
                Value::u(out_w, u64::from(self.ctx.urandom_range_i(hi, lo)))
            }
            SysFn::Dist(kind) => {
                let seed = int_arg(0).unwrap_or(0) as u32;
                let a = int_arg(1).unwrap_or(0) as u32;
                let b = int_arg(2).unwrap_or(0) as u32;
                Value::u(
                    out_w,
                    carcilator_rt::probdist::dist_packed(kind.code(), seed, a, b),
                )
            }
            SysFn::FinishLevel(l) => {
                self.ctx.set_finish_level(*l);
                Value::Void
            }
            SysFn::Finish { level } => {
                self.do_finish(vd.loc, *level, false);
                self.finish_in_fork(_tid, fr);
                Value::Void
            }
            SysFn::Stop { level } => {
                self.do_finish(vd.loc, *level, true);
                Value::Void
            }
            SysFn::StopIgnored => {
                Value::bit(bit_of(self.ctx.stop_ignored(FileLine::new(&file, line))))
            }
            SysFn::Severity { sev, fmt } => {
                let a = self.fmt_args(fr, &ids);
                let msg =
                    String::from_utf8_lossy(&render(&self.ctx, fmt, &a, unit, &module, &scope))
                        .into_owned();
                let msg = if msg.is_empty() { String::new() } else { msg };
                let fl = FileLine::new(&file, line);
                match sev {
                    Severity::Fatal => self.stop_run(&file, line, &msg),
                    Severity::Error => self.ctx.print_warn_error("%Error", fl, &msg),
                    Severity::Warning => self.ctx.print_warn_error("%Warning", fl, &msg),
                    Severity::Info => self.ctx.print_warn_error("-Info", fl, &msg),
                }
                Value::Void
            }
            SysFn::Clog2 => match ids.first().map(|v| fr.vals[v.index()].bits()) {
                Some(Ok(b)) => Value::Bits(b.clog2().resize(out_w)),
                _ => Value::u(out_w, 0),
            },
            SysFn::CountOnes => {
                let b = fr.vals[ids[0].index()].bits()?;
                Value::u(out_w, u64::from(b.count_ones()))
            }
            SysFn::CountBits { set } => {
                let b = fr.vals[ids[0].index()].bits()?;
                Value::u(out_w, u64::from(b.count_bits(*set)))
            }
            SysFn::OneHot => Value::bit(bit_of(fr.vals[ids[0].index()].bits()?.onehot())),
            SysFn::OneHot0 => Value::bit(bit_of(fr.vals[ids[0].index()].bits()?.onehot0())),
            SysFn::IsUnknown => Value::bit(bit_of(fr.vals[ids[0].index()].bits()?.has_unknown())),
            SysFn::Fopen => {
                let name =
                    String::from_utf8_lossy(&fr.vals[ids[0].index()].string_bytes()).into_owned();
                let mode = ids.get(1).map(|v| {
                    String::from_utf8_lossy(&fr.vals[v.index()].string_bytes()).into_owned()
                });
                let file = match mode.as_deref() {
                    Some(m) if m.starts_with('r') => std::fs::File::open(&name),
                    Some(m) if m.starts_with('a') => std::fs::OpenOptions::new()
                        .append(true)
                        .create(true)
                        .open(&name),
                    _ => std::fs::File::create(&name),
                };
                match file {
                    Ok(fh) if mode.is_none() => {
                        self.last_errno = 0;
                        // `$fopen(name)`: a multichannel descriptor with one channel bit (1..=30) set
                        match (1..31).find(|&i| self.mcd[i].is_none()) {
                            Some(i) => {
                                self.mcd[i] = Some(fh);
                                Value::u(out_w, 1u64 << i)
                            }
                            None => Value::u(out_w, 0),
                        }
                    }
                    Ok(fh) => {
                        // `$fopen(name, type)`: a file descriptor, bit 31 set
                        self.last_errno = 0;
                        let n = self.next_fd;
                        self.next_fd += 1;
                        self.files.insert(n, fh);
                        Value::u(out_w, u64::from(n | 0x8000_0000))
                    }
                    Err(e) => {
                        self.last_errno = e.raw_os_error().unwrap_or(0);
                        Value::u(out_w, 0)
                    }
                }
            }
            SysFn::Ferror => {
                Value::Bits(BitVec::from_i64(out_w.max(1), i64::from(self.last_errno)))
            }
            SysFn::FerrorMsg => {
                // 21.3.7: no error clears `str`
                Value::Str(if self.last_errno == 0 {
                    Vec::new()
                } else {
                    carcilator_rt::native::fileio::strerror(self.last_errno).into_bytes()
                })
            }
            SysFn::Fclose => {
                if let Some(x) = int_arg(0) {
                    let x = x as u32;
                    if x & 0x8000_0000 != 0 {
                        let n = x & 0x7fff_ffff;
                        self.files.remove(&n);
                        self.eof.remove(&n);
                        self.unget.remove(&n);
                    } else {
                        for i in 1..31 {
                            if x & (1 << i) != 0 {
                                self.mcd[i] = None;
                            }
                        }
                    }
                }
                Value::Void
            }
            SysFn::Feof => {
                let fd = fdk(int_arg(0).unwrap_or(0));
                Value::Bits(BitVec::from_i64(
                    out_w.max(1),
                    i64::from(self.eof.contains(&fd)),
                ))
            }
            SysFn::Fgetc => {
                let fd = fdk(int_arg(0).unwrap_or(0));
                if let Some(c) = self.unget.get_mut(&fd).and_then(Vec::pop) {
                    return Ok(Value::Bits(BitVec::from_i64(out_w.max(1), i64::from(c))));
                }
                let mut byte = [0u8];
                let got = self
                    .files
                    .get_mut(&fd)
                    .is_some_and(|fh| fh.read(&mut byte).unwrap_or(0) == 1);
                if got {
                    Value::Bits(BitVec::from_i64(out_w.max(1), i64::from(byte[0])))
                } else {
                    self.eof.insert(fd);
                    Value::Bits(BitVec::from_i64(out_w.max(1), -1))
                }
            }
            SysFn::Ungetc => {
                // `$ungetc(c, fd)`: pushed back for the next read, as C `ungetc` does.
                let fd = fdk(int_arg(1).unwrap_or(0));
                let c = int_arg(0).unwrap_or(0) as u8;
                let ok = self.files.contains_key(&fd);
                if ok {
                    self.unget.entry(fd).or_default().push(c);
                }
                self.eof.remove(&fd);
                Value::Bits(BitVec::from_i64(out_w.max(1), if ok { 0 } else { -1 }))
            }
            SysFn::Ftell => {
                let fd = fdk(int_arg(0).unwrap_or(0));
                let pos = self
                    .files
                    .get_mut(&fd)
                    .and_then(|fh| fh.stream_position().ok())
                    .map_or(-1, |p| p as i64);
                Value::Bits(BitVec::from_i64(out_w.max(1), pos))
            }
            SysFn::Fseek | SysFn::Rewind => {
                let fd = fdk(int_arg(0).unwrap_or(0));
                let to = if matches!(f, SysFn::Rewind) {
                    Some(std::io::SeekFrom::Start(0))
                } else {
                    let off = ids
                        .get(1)
                        .and_then(|v| fr.vals[v.index()].bits().ok())
                        .and_then(|b| b.to_i64(true))
                        .unwrap_or(0);
                    match int_arg(2) {
                        Some(0) => Some(std::io::SeekFrom::Start(off as u64)),
                        Some(1) => Some(std::io::SeekFrom::Current(off)),
                        Some(2) => Some(std::io::SeekFrom::End(off)),
                        _ => None,
                    }
                };
                self.eof.remove(&fd);
                let ok = to.is_some_and(|to| {
                    self.files
                        .get_mut(&fd)
                        .is_some_and(|fh| fh.seek(to).is_ok())
                });
                Value::Bits(BitVec::from_i64(out_w.max(1), if ok { 0 } else { -1 }))
            }
            SysFn::Fflush => {
                match int_arg(0).map(|x| x as u32) {
                    Some(x) if x & 0x8000_0000 != 0 => {
                        if let Some(f) = self.files.get_mut(&(x & 0x7fff_ffff)) {
                            let _ = f.flush();
                        }
                    }
                    Some(x) => {
                        for i in 1..31 {
                            if x & (1 << i) != 0
                                && let Some(f) = self.mcd[i].as_mut()
                            {
                                let _ = f.flush();
                            }
                        }
                    }
                    None => {
                        for f in self.files.values_mut() {
                            let _ = f.flush();
                        }
                        for f in self.mcd.iter_mut().flatten() {
                            let _ = f.flush();
                        }
                    }
                }
                Value::Void
            }
            SysFn::ReadMem { hex, .. } | SysFn::WriteMem { hex } => {
                let name =
                    String::from_utf8_lossy(&fr.vals[ids[0].index()].string_bytes()).into_owned();
                let Some(Arg::Place(p)) = args.get(1) else {
                    return Err("$readmem/$writemem needs a memory place".into());
                };
                let addr = |k: usize| {
                    ids.get(k)
                        .and_then(|v| fr.vals[v.index()].bits().ok())
                        .and_then(|b| b.to_i64(true))
                };
                let (start, finish) = (addr(1), addr(2));
                if matches!(f, SysFn::ReadMem { .. }) {
                    let had_finish = self.finish.is_some();
                    let lrm = matches!(f, SysFn::ReadMem { lrm: true, .. });
                    self.read_mem(fr, &name, p, *hex, start, finish, lrm)?;
                    // VL_READMEM_N: the error is `VL_FATAL_MT` (print, `Aborting...`, exit): nothing
                    // after the call runs, so the thread ends here (`$stop` lets its time step go on).
                    if !had_finish && self.finish.is_some() {
                        self.meta[_tid].finished_in_fork = true;
                    }
                } else {
                    self.write_mem(fr, &name, p, *hex, start, finish)?;
                }
                Value::Void
            }
            SysFn::MonitorOn => {
                self.monitor_off = false;
                if let Some(m) = self.monitor.as_mut() {
                    m.last = None;
                }
                Value::Void
            }
            SysFn::MonitorOff => {
                self.monitor_off = true;
                Value::Void
            }
            SysFn::Fgets => {
                let Some(Arg::Place(p)) = args.first() else {
                    return Err("$fgets needs a destination".into());
                };
                let fd = fdk(int_arg(0).unwrap_or(0));
                let mut line = Vec::new();
                if let Some(fh) = self.files.get_mut(&fd) {
                    let mut byte = [0u8];
                    loop {
                        if let Some(c) = self.unget.get_mut(&fd).and_then(Vec::pop) {
                            line.push(c);
                            if c == b'\n' {
                                break;
                            }
                            continue;
                        }
                        if fh.read(&mut byte).unwrap_or(0) != 1 {
                            self.eof.insert(fd);
                            break;
                        }
                        line.push(byte[0]);
                        if byte[0] == b'\n' {
                            break;
                        }
                    }
                }
                if let Some((loc, pty)) = self.resolve(&fr.env(), p)? {
                    let v = self.scan_value(pty, b's', &line);
                    self.store(&loc, pty, v, None);
                }
                Value::u(out_w, line.len() as u64)
            }
            SysFn::Fread => {
                let Some(Arg::Place(p)) = args.first() else {
                    return Err("$fread needs a destination".into());
                };
                let fd = fdk(int_arg(0).unwrap_or(0));
                let n = self.fread(fr, p, fd, int_arg(1).map(|v| v as i64), int_arg(2))?;
                Value::u(out_w, n)
            }
            SysFn::Fscanf { fmt } | SysFn::Sscanf { fmt } => {
                let from_file = matches!(f, SysFn::Fscanf { .. });
                let src = fr.vals[ids[0].index()].string_bytes();
                let fd = if from_file {
                    fdk(int_arg(0).unwrap_or(0))
                } else {
                    0
                };
                let (input, origin) = if from_file {
                    let mut rest = Vec::new();
                    let mut at = 0;
                    if let Some(fh) = self.files.get_mut(&fd) {
                        at = fh.stream_position().unwrap_or(0);
                        let _ = fh.read_to_end(&mut rest);
                    }
                    (rest, at)
                } else {
                    (src, 0)
                };
                let widths: Vec<u32> = args
                    .iter()
                    .filter_map(|a| match a {
                        Arg::Place(p) => Some(p),
                        Arg::Val(_) => None,
                    })
                    .map(|p| {
                        self.resolve(&fr.env(), p)
                            .ok()
                            .flatten()
                            .map_or(0, |(_, pty)| self.pty_width(pty))
                    })
                    .collect();
                let (items, used) =
                    carcilator_rt::native::scanio::scan_w(fmt.as_bytes(), &input, &widths);
                if from_file && let Some(fh) = self.files.get_mut(&fd) {
                    let _ = fh.seek(std::io::SeekFrom::Start(origin + used as u64));
                    if used >= input.len() {
                        self.eof.insert(fd);
                    }
                }
                let places: Vec<&Place> = args
                    .iter()
                    .filter_map(|a| match a {
                        Arg::Place(p) => Some(p),
                        Arg::Val(_) => None,
                    })
                    .collect();
                let mut n = 0i64;
                for (it, p) in items.iter().zip(places) {
                    if let Some((loc, pty)) = self.resolve(&fr.env(), p)? {
                        let v = self.scan_value(pty, it.conv, &it.text);
                        self.store(&loc, pty, v, None);
                    }
                    n += 1;
                }
                if n == 0 && input[used..].iter().all(u8::is_ascii_whitespace) {
                    n = -1;
                }
                Value::Bits(BitVec::from_i64(out_w.max(1), n))
            }
            SysFn::AssertCtl { directives } => {
                // VerilatedContext::assertCtl takes the low 32 bits of each argument.
                let arg = |i: usize| {
                    ids.get(i)
                        .and_then(|v| fr.vals[v.index()].bits().ok().map(BitVec::low_u64))
                        .unwrap_or(0) as u32
                };
                let (ctl, types) = (arg(0), arg(1));
                if ids.len() > 2 {
                    // a scope list (20.11): the levels, then the targets' hierarchical paths
                    let targets = ids[3..]
                        .iter()
                        .map(|v| {
                            String::from_utf8_lossy(&fr.vals[v.index()].string_bytes()).into_owned()
                        })
                        .collect();
                    self.ctx
                        .assert_ctl_scoped(ctl, types, u32::from(*directives), arg(2), targets);
                } else {
                    self.ctx.assert_ctl(ctl, types, u32::from(*directives));
                }
                Value::u(out_w.max(1), 0)
            }
            SysFn::AssertCtlGet {
                query,
                types,
                directives,
                label,
            } => {
                use carcilator_rt::assertctl::AssertQuery as Q;
                let q = match query {
                    carc_ir::AssertQuery::On => Q::On,
                    carc_ir::AssertQuery::Kill => Q::Kill,
                    carc_ir::AssertQuery::PassOnVacuous => Q::PassOnVacuous,
                    carc_ir::AssertQuery::PassOnNonvacuous => Q::PassOnNonvacuous,
                    carc_ir::AssertQuery::FailOn => Q::FailOn,
                    carc_ir::AssertQuery::AnyOn => Q::AnyOn,
                    carc_ir::AssertQuery::Pristine => Q::Pristine,
                };
                let v = if self.d.assert_scoped {
                    self.ctx.assert_ctl_get_at(
                        q,
                        u32::from(*types),
                        u32::from(*directives),
                        &scope,
                        label,
                    )
                } else {
                    self.ctx
                        .assert_ctl_get(q, u32::from(*types), u32::from(*directives))
                };
                Value::u(out_w.max(1), u64::from(v))
            }
            SysFn::System => {
                let Some(v) = ids.first() else {
                    return Ok(Value::u(out_w.max(1), 0));
                };
                let cmd = String::from_utf8_lossy(&fr.vals[v.index()].string_bytes()).into_owned();
                // The command's output must follow what the simulation printed so far.
                self.ctx.flush();
                let code = std::process::Command::new("sh")
                    .args(["-c", &cmd])
                    .status()
                    .ok()
                    .and_then(|s| s.code())
                    .unwrap_or(-1);
                Value::Bits(BitVec::from_i64(out_w.max(1), i64::from(code)))
            }
            SysFn::TestPlusargs => {
                self.ctx.arg_plus_match("\u{1}"); // the one-time "commandArgs missing" fatal
                let s =
                    String::from_utf8_lossy(&fr.vals[ids[0].index()].string_bytes()).into_owned();
                let hit = self
                    .opts
                    .plusargs
                    .iter()
                    .any(|a| a.trim_start_matches('+').starts_with(&s));
                Value::bit(bit_of(hit))
            }
            SysFn::ValuePlusargs { fmt } => {
                self.ctx.arg_plus_match("\u{1}");
                let (name, conv) = fmt.split_once('%').unwrap_or((fmt.as_str(), "d"));
                let conv = conv.chars().next().unwrap_or('d');
                let found = self.opts.plusargs.iter().find_map(|a| {
                    a.trim_start_matches('+')
                        .strip_prefix(name)
                        .map(str::to_string)
                });
                match (found, args.first()) {
                    (Some(text), Some(Arg::Place(p))) => {
                        if let Some((loc, pty)) = self.resolve(&fr.env(), p)? {
                            let conv = match conv {
                                'x' => b'h',
                                c => c as u8,
                            };
                            let val = self.scan_value(pty, conv, text.as_bytes());
                            self.store(&loc, pty, val, None);
                        }
                        Value::bit(Bit::One)
                    }
                    _ => Value::bit(Bit::Zero),
                }
            }
            SysFn::Timeformat => {
                let n = |k: usize| int_arg(k).map(|x| x as i32);
                let units = ids
                    .first()
                    .and_then(|v| fr.vals[v.index()].bits().ok())
                    .and_then(|b| b.to_i64(true))
                    .map(|x| x as i32);
                let suffix = ids.get(2).map(|v| {
                    String::from_utf8_lossy(&fr.vals[v.index()].string_bytes()).into_owned()
                });
                self.ctx.timeformat(units, n(1), suffix.as_deref(), n(3));
                Value::Void
            }
            SysFn::PrintTimescale(paren) => {
                let name = self.d.defs[self.d.insts[fr.inst].def].name.as_str();
                let name = if *paren {
                    format!("({name})")
                } else {
                    name.to_string()
                };
                let s = format!(
                    "Time scale of {} is {} / {}\n",
                    // the module's own name (V3LinkParse.cpp:1049: `nodep->name(m_modp->name())`)
                    name,
                    scale_str(unit),
                    scale_str(i32::from(if *paren {
                        self.d.defs[self.d.insts[fr.inst].def].time_precision.0
                    } else {
                        self.d.timescale.precision.0
                    })),
                );
                self.ctx.print(s.as_bytes());
                Value::Void
            }
            SysFn::DumpFile => {
                self.ctx.dumpfile = match ids.first() {
                    Some(a) => {
                        String::from_utf8_lossy(&fr.vals[a.index()].string_bytes()).into_owned()
                    }
                    // 21.7.1.1: the default file.
                    None => "dump.vcd".to_string(),
                };
                Value::Void
            }
            // The interpreter has no waveform dumper (`--trace` needs the native generator): it
            // only reports what Verilator does around the open.
            SysFn::DumpVars {
                lrm: true, targets, ..
            } => {
                let levels = match ids.first().map(|a| &fr.vals[a.index()]) {
                    Some(Value::Bits(b)) => b.to_u64().unwrap_or(0) as u32,
                    _ => 0,
                };
                self.lrm_vars(levels, targets.clone());
                Value::Void
            }
            SysFn::DumpPorts {
                targets,
                file: has_file,
            } => {
                let text = |k: usize| {
                    ids.get(k).map_or(String::new(), |a| {
                        String::from_utf8_lossy(&fr.vals[a.index()].string_bytes()).into_owned()
                    })
                };
                let scope = text(0);
                let file = if *has_file { text(1) } else { String::new() };
                let targets = if targets.is_empty() {
                    vec![scope]
                } else {
                    targets.clone()
                };
                self.lrm_ports(&targets, &file);
                Value::Void
            }
            SysFn::DumpPortsCtl { op, file: has_file } => {
                use carcilator_rt::lrm_dump::PortsOp;
                let first = usize::from(*op == DumpOp::Limit);
                let file = has_file.then(|| {
                    ids.get(first).map_or(String::new(), |a| {
                        String::from_utf8_lossy(&fr.vals[a.index()].string_bytes()).into_owned()
                    })
                });
                let o = match op {
                    DumpOp::Off => PortsOp::Off,
                    DumpOp::On => PortsOp::On,
                    DumpOp::All => PortsOp::All,
                    DumpOp::Flush => PortsOp::Flush,
                    DumpOp::Limit => {
                        PortsOp::Limit(match ids.first().map(|a| &fr.vals[a.index()]) {
                            Some(Value::Bits(b)) => b.to_u64().unwrap_or(0),
                            _ => 0,
                        })
                    }
                };
                self.ports.ctl(o, file.as_deref());
                Value::Void
            }
            SysFn::DumpCtl(op) => {
                use carcilator_rt::lrm_dump::lrm::Req;
                let r = match op {
                    DumpOp::Off => Req::Off,
                    DumpOp::On => Req::On,
                    DumpOp::All => Req::All,
                    DumpOp::Flush => Req::Flush,
                    DumpOp::Limit => Req::Limit(match ids.first().map(|a| &fr.vals[a.index()]) {
                        Some(Value::Bits(b)) => b.to_u64().unwrap_or(0),
                        _ => 0,
                    }),
                };
                self.lrm.ctl(r);
                Value::Void
            }
            SysFn::DumpVars { trace, .. } => {
                if *trace {
                    let _ = self.ctx.dump_open_request();
                } else {
                    let msg = format!(
                        "-Info: {file}:{line}: $dumpvar ignored, as Verilated without --trace\n"
                    );
                    self.ctx.print(msg.as_bytes());
                }
                Value::Void
            }
            SysFn::Ignored(_) => Value::Void,
        })
    }

    /// The associative array behind `p`: its location, key type, element type and element width.
    #[allow(clippy::type_complexity)]
    fn assoc_target(
        &mut self,
        fr: &Frame<'d>,
        p: &Place,
    ) -> Res<Option<(Loc, Option<TypeId>, TypeId, u32)>> {
        let Some((loc, PTy::T(t))) = self.resolve(&fr.env(), p)? else {
            return Ok(None);
        };
        let Type::Assoc { elem, key } = self.d.types.get(t) else {
            return Ok(None);
        };
        let (elem, key) = (*elem, *key);
        let w = self.d.types.bits_info(elem).map_or(1, |i| i.width);
        Ok(Some((loc, key, elem, w)))
    }

    /// An address as a key of the array's index type.
    fn assoc_key(&self, key: Option<TypeId>, addr: i64) -> (Value, bool) {
        let info = key.and_then(|k| self.d.types.bits_info(k));
        let w = info.map_or(32, |i| i.width);
        (
            Value::Bits(BitVec::from_i64(w, addr)),
            info.is_some_and(|i| i.signed),
        )
    }

    /// The unpacked memory behind `p`: its location, declared index range and element count.
    fn mem_target(&mut self, fr: &Frame<'d>, p: &Place) -> Res<Option<(Loc, Range, Vec<Value>)>> {
        let Some((loc, pty)) = self.resolve(&fr.env(), p)? else {
            return Ok(None);
        };
        let Value::Array(items) = self.get_loc(&loc) else {
            return Err("$readmem/$writemem target is not an unpacked array".into());
        };
        let range = match pty {
            PTy::T(t) => match self.d.types.get(t) {
                Type::Unpacked { range, .. } => *range,
                _ => Range {
                    left: 0,
                    right: items.len() as i32 - 1,
                },
            },
            PTy::Raw(..) => Range {
                left: 0,
                right: items.len() as i32 - 1,
            },
        };
        Ok(Some((loc, range, items)))
    }

    /// The element paths of a multi-dimensional unpacked memory in Verilator's `$readmem`
    /// order (`VL_READMEM_N` over the flattened storage, `arrayUnpackedElements`): every
    /// dimension walks from its lowest index up, the rightmost fastest. `None` for one
    /// dimension.
    fn mem_leaves(&mut self, fr: &Frame<'d>, p: &Place) -> Res<Option<Vec<Vec<usize>>>> {
        let Some((_, PTy::T(t))) = self.resolve(&fr.env(), p)? else {
            return Ok(None);
        };
        let mut dims = Vec::new();
        let mut ty = t;
        while let Type::Unpacked { elem, range } = self.d.types.get(ty) {
            dims.push(*range);
            ty = *elem;
        }
        if dims.len() < 2 {
            return Ok(None);
        }
        let mut paths = vec![Vec::new()];
        for r in dims {
            let lo = i64::from(r.left.min(r.right));
            paths = paths
                .into_iter()
                .flat_map(|pre| {
                    (0..i64::from(r.len())).map(move |k| {
                        let mut v = pre.clone();
                        v.push(r.position(lo + k).unwrap_or(0) as usize);
                        v
                    })
                })
                .collect();
        }
        Ok(Some(paths))
    }

    /// LRM 21.4: addresses count from the lowest declared address upward unless `start`/`finish`
    /// say otherwise (`start > finish` walks downward).
    fn mem_walk(range: Range, start: Option<i64>, finish: Option<i64>) -> (i64, i64) {
        let lowest = i64::from(range.left.min(range.right));
        let start = start.unwrap_or(lowest);
        let step = match finish {
            Some(f) if f < start => -1,
            _ => 1,
        };
        (start, step)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_mem(
        &mut self,
        fr: &Frame<'d>,
        name: &str,
        p: &Place,
        hex: bool,
        start: Option<i64>,
        finish: Option<i64>,
        lrm: bool,
    ) -> Res<()> {
        let Ok(bytes) = std::fs::read(name) else {
            // VlReadMem::VlReadMem
            self.ctx.print_warn_error(
                "%Warning",
                FileLine::new(name, 0),
                "$readmem file not found",
            );
            return Ok(());
        };
        let text: String = bytes.iter().map(|&c| c as char).collect();
        // An associative array takes entries at the file's addresses (VL_READMEM_N for
        // VlAssocArray); there is no declared range to bound them.
        let assoc = self.assoc_target(fr, p)?;
        let (loc, range, items) = match &assoc {
            Some((loc, ..)) => (loc.clone(), Range { left: 0, right: -1 }, Vec::new()),
            None => match self.mem_target(fr, p)? {
                Some(t) => t,
                None => return Ok(()),
            },
        };
        let lsb = match &assoc {
            Some(_) => 0,
            None => i64::from(range.left.min(range.right)),
        };
        let leaves = match &assoc {
            Some(_) => None,
            None => self.mem_leaves(fr, p)?,
        };
        // VL_READMEM_N: `start` below the first row is the first row; `end` defaults to ~0.
        let start_u = start.map_or(lsb, |v| v.max(lsb)) as u64;
        let end_u = finish.map_or(u64::MAX, |v| v as u64);
        let mut scan = MemScan::new(&text, hex, start_u, end_u);
        let arr_hi = match &leaves {
            Some(ls) => lsb + ls.len() as i64 - 1,
            None => lsb + i64::from((range.left - range.right).abs()),
        };
        let (lo, hi) = match finish {
            None => (start_u as i64, arr_hi),
            Some(f) => (
                (start_u as i64).min(f).max(lsb),
                (start_u as i64).max(f).min(arr_hi),
            ),
        };
        let mut fatal = None;
        while let Some((addr_u, tok, line)) = match scan.get() {
            Ok(v) => v,
            Err(msg) => {
                fatal = Some((scan.line, msg));
                None
            }
        } {
            let addr = addr_u as i64;
            if lrm && assoc.is_none() && (addr < lo || addr > hi) {
                // IEEE 1800-2023 21.4: words past the range are dropped and end the load; an `@address`
                // outside it is an error that ends the load.
                if scan.last_fresh {
                    self.ctx.print_warn_error(
                        "%Error",
                        FileLine::new(name, line as i32),
                        "$readmem file address outside the specified range (IEEE 1800-2023 21.4)",
                    );
                } else if !scan.any_addr {
                    self.ctx.print_warn_error(
                        "%Warning",
                        FileLine::new(name, line as i32),
                        "$readmem file has more data than the specified range (IEEE 1800-2023 21.4)",
                    );
                }
                break;
            }
            let (pos, w) = match &assoc {
                Some((_, _, _, ew)) => (0, *ew),
                None => {
                    // VL_READMEM_N: an address outside the array is fatal.
                    let cur = match &leaves {
                        Some(ls) => usize::try_from(addr - lsb).ok().and_then(|k| {
                            let path = ls.get(k)?;
                            let mut v = items.get(path[0])?;
                            for &i in &path[1..] {
                                let Value::Array(sub) = v else { return None };
                                v = sub.get(i)?;
                            }
                            v.bits().ok().map(|b| (k as u32, b.width()))
                        }),
                        None => {
                            range
                                .position(addr)
                                .and_then(|pos| match items.get(pos as usize) {
                                    Some(Value::Bits(cur)) => Some((pos, cur.width())),
                                    _ => None,
                                })
                        }
                    };
                    let Some(pw) = cur else {
                        fatal = Some((line, "$readmem file address beyond bounds of array"));
                        break;
                    };
                    pw
                }
            };
            let mut b = BitVec::zero(w);
            let bpd = if hex { 4 } else { 1 };
            for (i, c) in tok.chars().rev().filter(|c| *c != '_').enumerate() {
                let digit = match c.to_ascii_lowercase() {
                    'x' => Err(Bit::X),
                    'z' => Err(Bit::Z),
                    d => d.to_digit(16).ok_or(Bit::X),
                };
                for k in 0..bpd {
                    let pos = (i as u32) * bpd + k;
                    if pos >= w {
                        break;
                    }
                    b.set_bit(
                        pos,
                        match digit {
                            Ok(v) => bit_of((v >> k) & 1 == 1),
                            Err(u) => u,
                        },
                    );
                }
            }
            let mut sub = loc.clone();
            match &assoc {
                Some((_, key, elem, _)) => {
                    let (kv, signed) = self.assoc_key(*key, addr);
                    let default = default_value(&self.d.types, *elem, self.opts.x_initial);
                    sub.steps.push(Step::Key {
                        key: Rc::new(kv),
                        signed,
                        default: Rc::new(default),
                    });
                }
                None => match &leaves {
                    Some(ls) => sub
                        .steps
                        .extend(ls[pos as usize].iter().map(|&i| Step::Elem(i))),
                    None => sub.steps.push(Step::Elem(pos as usize)),
                },
            }
            self.store(&sub, PTy::Raw(w, true), Value::Bits(b), None);
        }
        if let Some((line, msg)) = scan.warning.take() {
            self.ctx
                .print_warn_error("%Warning", FileLine::new(name, line as i32), msg);
        }
        if let Some((line, msg)) = fatal {
            self.stop_run(name, line as i32, msg);
        }
        Ok(())
    }

    /// `$writememh`/`$writememb`: one word per line, lower-case digits, no address lines
    /// (the layout Verilator writes; LRM 21.4.3 makes the `@` lines optional).
    fn write_mem(
        &mut self,
        fr: &Frame<'d>,
        name: &str,
        p: &Place,
        hex: bool,
        start: Option<i64>,
        finish: Option<i64>,
    ) -> Res<()> {
        let mut out = String::new();
        if let Some((loc, ..)) = self.assoc_target(fr, p)? {
            // VL_WRITEMEM_N for VlAssocArray: the entries inside [lo, hi] in key order (reverse
            // when start > finish), an `@addr` line wherever the address is not the next one.
            let (s0, e0) = (
                start.unwrap_or(0) as u64,
                finish.map_or(u64::MAX, |f| f as u64),
            );
            let (lo, hi) = (s0.min(e0), s0.max(e0));
            let Value::Map(m) = self.get_loc(&loc) else {
                return Err("$writemem: not an associative array".into());
            };
            let mut ents: Vec<(u64, &Value)> = m
                .iter()
                .filter_map(|(k, v)| match k {
                    Value::Bits(b) => Some((b.low_u64(), v)),
                    _ => None,
                })
                .filter(|(a, _)| *a >= lo && *a <= hi)
                .collect();
            let desc = s0 > e0;
            if desc {
                ents.reverse();
            }
            let mut next = 0u64;
            for (a, v) in ents {
                let Value::Bits(b) = v else {
                    return Err("$writemem: element is not a vector".into());
                };
                if a != next {
                    out.push_str(&format!("@{a:x}\n"));
                }
                next = if desc { a.wrapping_sub(1) } else { a + 1 };
                out.push_str(&Self::mem_word_text(b, hex));
                out.push('\n');
            }
            return std::fs::write(name, out).map_err(|e| format!("$writemem: {name}: {e}"));
        }
        let Some((_, range, items)) = self.mem_target(fr, p)? else {
            return Ok(());
        };
        if let Some(leaves) = self.mem_leaves(fr, p)? {
            // VL_WRITEMEM_N over the flattened storage, addresses from the outer lowest index.
            let lsb = i64::from(range.left.min(range.right));
            let (mut addr, step) = Self::mem_walk(range, start, finish);
            let last = finish.unwrap_or(lsb + leaves.len() as i64 - 1);
            while (last - addr) * step >= 0 {
                let Some(path) = usize::try_from(addr - lsb).ok().and_then(|k| leaves.get(k))
                else {
                    break;
                };
                let mut v = items.get(path[0]);
                for &i in &path[1..] {
                    v = match v {
                        Some(Value::Array(sub)) => sub.get(i),
                        _ => None,
                    };
                }
                let Some(Value::Bits(b)) = v else {
                    return Err("$writemem: element is not a vector".into());
                };
                out.push_str(&Self::mem_word_text(b, hex));
                out.push('\n');
                addr += step;
            }
            return std::fs::write(name, out).map_err(|e| format!("$writemem: {name}: {e}"));
        }
        let (mut addr, step) = Self::mem_walk(range, start, finish);
        let last = finish.unwrap_or(i64::from(range.left.max(range.right)));
        while (last - addr) * step >= 0 {
            let Some(pos) = range.position(addr) else {
                break;
            };
            let Some(Value::Bits(b)) = items.get(pos as usize) else {
                return Err("$writemem: element is not a vector".into());
            };
            out.push_str(&Self::mem_word_text(b, hex));
            out.push('\n');
            addr += step;
        }
        std::fs::write(name, out).map_err(|e| format!("$writemem: {name}: {e}"))
    }

    /// `$fread` (VL_FREAD_I): raw bytes, most significant byte of each element first; an unpacked
    /// array is filled from its lowest address (or `start`) for at most `count` elements.
    /// Returns the number of bytes read.
    fn fread(
        &mut self,
        fr: &Frame<'d>,
        p: &Place,
        fd: u32,
        start: Option<i64>,
        count: Option<u64>,
    ) -> Res<u64> {
        let Some((loc, pty)) = self.resolve(&fr.env(), p)? else {
            return Ok(0);
        };
        let (range, widths) = match self.get_loc(&loc) {
            Value::Array(_) => {
                let (_, range, items) = self
                    .mem_target(fr, p)?
                    .ok_or_else(|| "$fread: no destination".to_string())?;
                let ws: Vec<u32> = items
                    .iter()
                    .map(|v| v.bits().map_or(1, BitVec::width))
                    .collect();
                (Some(range), ws)
            }
            _ => (None, vec![self.pty_width(pty).max(1)]),
        };
        // Elements fill upward from the lowest declared address, whichever way the range runs.
        let lowest = range.map_or(0, |r| i64::from(r.left.min(r.right)));
        let first = start.map_or(0, |s| (s - lowest).max(0) as usize);
        let limit =
            (widths.len() - first.min(widths.len())).min(count.map_or(usize::MAX, |c| c as usize));
        let slot = |k: usize| -> usize {
            range.map_or(0, |r| {
                r.position(lowest + (first + k) as i64).unwrap_or(0) as usize
            })
        };
        let mut total = 0u64;
        let mut byte = [0u8];
        'elems: for k in 0..limit {
            let w = widths[slot(k)];
            let top = ((w - 1) & !7) as i32;
            let mut b = BitVec::zero(w);
            let mut shift = top;
            let mut got = false;
            while shift >= 0 {
                let ok = self
                    .files
                    .get_mut(&fd)
                    .is_some_and(|fh| fh.read(&mut byte).unwrap_or(0) == 1);
                if !ok {
                    self.eof.insert(fd);
                    if got {
                        self.fread_store(&loc, range.is_some(), slot(k), w, b);
                    }
                    break 'elems;
                }
                got = true;
                total += 1;
                for bit in 0..8 {
                    let at = shift as u32 + bit;
                    if at < w {
                        b.set_bit(at, bit_of((byte[0] >> bit) & 1 == 1));
                    }
                }
                shift -= 8;
            }
            self.fread_store(&loc, range.is_some(), slot(k), w, b);
        }
        Ok(total)
    }

    fn fread_store(&mut self, loc: &Loc, array: bool, pos: usize, w: u32, b: BitVec) {
        let mut sub = loc.clone();
        if array {
            sub.steps.push(Step::Elem(pos));
        }
        self.store(&sub, PTy::Raw(w, true), Value::Bits(b), None);
    }

    /// One memory word as hex or binary digits (X and Z kept), most significant first.
    fn mem_word_text(b: &BitVec, hex: bool) -> String {
        let mut out = String::new();
        let bpd = if hex { 4 } else { 1 };
        for d in (0..b.width().div_ceil(bpd)).rev() {
            let digit = b.sel(i64::from(d * bpd), bpd.min(b.width() - d * bpd));
            out.push(if digit.has_unknown() {
                // A digit that mixes X and Z prints X; all-Z prints z.
                if digit
                    .unk_plane()
                    .iter()
                    .zip(digit.val_plane())
                    .all(|(u, v)| u & v == *u)
                {
                    'z'
                } else {
                    'x'
                }
            } else {
                char::from_digit(digit.low_u64() as u32, 16).unwrap_or('0')
            });
        }
        out
    }

    /// A scanned token as the value of a destination of type `pty`.
    fn scan_value(&self, pty: PTy, conv: u8, text: &[u8]) -> Value {
        let kind = match pty {
            PTy::T(t) => match self.d.types.get(t) {
                Type::String => 's',
                Type::Real(_) => 'r',
                _ => 'b',
            },
            PTy::Raw(..) => 'b',
        };
        let s = String::from_utf8_lossy(text);
        match (kind, conv) {
            ('s', _) => Value::Str(text.to_vec()),
            ('r', b'f') => Value::Real(s.trim().parse().unwrap_or(0.0)),
            ('r', b's' | b'c') => Value::Real(0.0),
            ('r', c) => Value::Real(digits_to_bits(64, c, text).to_i64(true).unwrap_or(0) as f64),
            (_, b'f') => {
                let r: f64 = s.trim().parse().unwrap_or(0.0);
                Value::Bits(BitVec::from_i64(
                    self.pty_width(pty).max(1),
                    r.round() as i64,
                ))
            }
            (_, b's' | b'c') => {
                let w = self.pty_width(pty).max(1);
                let mut b = BitVec::zero(w);
                for (i, c) in text.iter().rev().enumerate() {
                    b.set_slice(i as i64 * 8, &BitVec::from_u64(8, u64::from(*c)));
                }
                Value::Bits(b)
            }
            (_, c @ (b'u' | b'z')) => {
                Value::Bits(binary_to_bits(self.pty_width(pty).max(1), c, text))
            }
            (_, c) => Value::Bits(digits_to_bits(self.pty_width(pty).max(1), c, text)),
        }
    }

    // ------------------------------------------------------------------------------------
    // Postponed region
    // ------------------------------------------------------------------------------------

    /// Re-evaluate the pure ops of a snapshot's block (prefix before the call) against the
    /// current state, so `$strobe`/`$monitor` arguments observe end-of-time-step values.
    fn refresh(&self, p: &mut Postponed<'d>) {
        let fr = &mut p.frame;
        let blk = &fr.body.blocks[fr.block];
        for &vid in blk.ops.iter().take(fr.pc.saturating_sub(1)) {
            let vd = &fr.body.values[vid];
            // `$time` & co. read the time of the report (21.2.3: "$time ... not monitored")
            match &vd.op {
                Op::SysCall(SysFn::Time | SysFn::STime, _) => {
                    let w = self.d.types.bits_info(vd.ty).map_or(64, |i| i.width);
                    let f = self.tfactor(fr.inst).max(1);
                    fr.vals[vid.index()] = Value::u(w, (self.ctx.time + f / 2) / f);
                    continue;
                }
                Op::SysCall(SysFn::RealTime, _) => {
                    let f = self.tfactor(fr.inst).max(1);
                    fr.vals[vid.index()] = Value::Real(self.ctx.time as f64 / f as f64);
                    continue;
                }
                _ => {}
            }
            if matches!(
                vd.op,
                Op::Write { .. }
                    | Op::Call { .. }
                    | Op::SysCall(..)
                    | Op::Agg { .. }
                    | Op::New { .. }
                    | Op::Dpi(..)
                    | Op::DpiCall { .. }
                    | Op::Trigger(_)
                    | Op::NbTrigger(_)
                    | Op::Disable(_)
                    | Op::ScopeLeave(_)
            ) {
                continue;
            }
            if let Ok(v) = self.eval_pure(&fr.env(), vd) {
                fr.vals[vid.index()] = v;
            }
        }
    }

    pub(crate) fn postponed(&mut self) -> Res<()> {
        // the Observed region: pending `unique`/`priority` reports mature
        // reported in source order (stable), whatever order the processes ran in
        let mut v = std::mem::take(&mut self.viol);
        v.sort_by(|a, b| (&a.1, a.2).cmp(&(&b.1, b.2)));
        for (_, f, l, m) in v {
            self.ctx
                .warn(carcilator_rt::context::FileLine::new(&f, l), m);
        }
        let strobes = std::mem::take(&mut self.strobes);
        for mut p in strobes {
            self.refresh(&mut p);
            self.print_postponed(&p);
        }
        if self.monitor_off {
            return Ok(());
        }
        if let Some(mut m) = self.monitor.take() {
            self.refresh(&mut m);
            // the time functions are evaluated for the line but never trigger it (21.2.3)
            let vals: Vec<Value> = m
                .args
                .iter()
                .filter(|v| {
                    !matches!(
                        m.frame.body.values[**v].op,
                        Op::SysCall(SysFn::Time | SysFn::STime | SysFn::RealTime, _)
                    )
                })
                .map(|v| m.frame.vals[v.index()].clone())
                .collect();
            if m.last.as_ref() != Some(&vals) {
                self.print_postponed(&m);
                m.last = Some(vals);
            }
            self.monitor = Some(m);
        }
        Ok(())
    }

    fn print_postponed(&mut self, p: &Postponed<'d>) {
        let (module, scope) = self.scope_names(p.frame.inst);
        let unit = self.unit_of(p.frame.inst);
        let a = self.fmt_args(&p.frame, &p.args);
        let mut b = render(&self.ctx, &p.fmt, &a, unit, &module, &scope);
        b.push(b'\n');
        self.emit(p.fd, &b);
    }
}

fn bit_of(b: bool) -> Bit {
    if b { Bit::One } else { Bit::Zero }
}

/// The file-table key of a read-side descriptor (21.3.1): bit 31 marks a file descriptor, anything
/// else (a multichannel descriptor) names no readable file.
fn fdk(x: u64) -> u32 {
    let x = x as u32;
    if x & 0x8000_0000 != 0 {
        x & 0x7fff_ffff
    } else {
        u32::MAX
    }
}

fn scale_str(e: i32) -> String {
    // 1, 10 or 100 of the engineering unit at or above 10^e.
    let k = e.div_euclid(3).clamp(-5, 0);
    let mag = 10i64.pow((e - 3 * k).clamp(0, 2) as u32);
    let u = ["fs", "ps", "ns", "us", "ms", "s"][(k + 5) as usize];
    format!("{mag}{u}")
}

/// Digits of a scanned integer (conversion `d`, `h`/`x`, `o`, `b`) as a vector of `w` bits.
/// `x`/`z`/`?` digits give unknown bits (LRM 21.3.4.3).
/// The value of the raw bytes `%u` / `%z` read (see `scanio::binary_to_bits`).
fn binary_to_bits(w: u32, conv: u8, text: &[u8]) -> BitVec {
    let mut b = BitVec::zero(w);
    let stride = if conv == b'u' { 4 } else { 8 };
    for i in 0..w {
        let (word, bit) = ((i / 32) as usize, i % 32);
        let at = |plane: usize| -> bool {
            text.get(word * stride + plane * 4 + (bit / 8) as usize)
                .is_some_and(|byte| (byte >> (bit % 8)) & 1 == 1)
        };
        let (a, unk) = (at(0), conv == b'z' && at(1));
        b.set_bit(
            i,
            match (a, unk) {
                (false, false) => Bit::Zero,
                (true, false) => Bit::One,
                (false, true) => Bit::Z,
                (true, true) => Bit::X,
            },
        );
    }
    b
}

fn digits_to_bits(w: u32, conv: u8, text: &[u8]) -> BitVec {
    let (neg, text) = match text.first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let digits: Vec<u8> = text.iter().copied().filter(|c| *c != b'_').collect();
    let unk = |c: &u8| matches!(c.to_ascii_lowercase(), b'x' | b'z' | b'?');
    if conv == b'd' || conv == b't' {
        if !digits.is_empty() && digits.iter().all(unk) {
            let z = !digits[0].eq_ignore_ascii_case(&b'x');
            return BitVec::splat(w, if z { Bit::Z } else { Bit::X });
        }
        let v = digits.iter().fold(0u64, |a, c| {
            a.wrapping_mul(10).wrapping_add(u64::from(c - b'0'))
        });
        let v = if neg { v.wrapping_neg() } else { v };
        let b = BitVec::from_u64(64, v);
        return if w >= 64 {
            b.extend(w, neg)
        } else {
            b.resize(w)
        };
    }
    let bpd = match conv {
        b'h' | b'x' => 4,
        b'o' => 3,
        _ => 1,
    };
    let mut b = BitVec::zero(w);
    for (i, c) in digits.iter().rev().enumerate() {
        for k in 0..bpd {
            let pos = i as u32 * bpd + k;
            if pos >= w {
                break;
            }
            b.set_bit(
                pos,
                if unk(c) {
                    if c.eq_ignore_ascii_case(&b'x') {
                        Bit::X
                    } else {
                        Bit::Z
                    }
                } else {
                    bit_of((char::from(*c).to_digit(16).unwrap_or(0) >> k) & 1 == 1)
                },
            );
        }
    }
    b
}

/// `VlReadMem::get` (verilated.cpp): the `$readmem` file scanner, one character at a time.
struct MemScan<'t> {
    text: &'t [u8],
    pos: usize,
    hex: bool,
    end: u64,
    descending: bool,
    addr: u64,
    any_addr: bool,
    /// An `@address` was read since the last value returned / the address of the value last
    /// returned came from one.
    fresh: bool,
    last_fresh: bool,
    line: u32,
    /// The "file ended before specified final address" warning, once seen.
    warning: Option<(u32, &'static str)>,
}

impl<'t> MemScan<'t> {
    fn new(text: &'t str, hex: bool, start: u64, end: u64) -> Self {
        MemScan {
            text: text.as_bytes(),
            pos: 0,
            hex,
            end,
            descending: start > end,
            addr: start,
            any_addr: false,
            fresh: false,
            last_fresh: false,
            line: 0, // m_linenum starts at 0 (verilated_types.h)
            warning: None,
        }
    }

    /// The next `(address, digits, line)`, `None` at the end of the file, or a fatal message.
    fn get(&mut self) -> Result<Option<(u64, String, u32)>, &'static str> {
        let mut value = String::new();
        let (mut in_data, mut ignore_eol, mut ignore_comment, mut reading_addr) =
            (false, false, false, false);
        let mut last = b' ';
        while self.pos < self.text.len() {
            let c = self.text[self.pos];
            let is_bin = matches!(c, b'0' | b'1' | b'x' | b'X' | b'z' | b'Z');
            let is_hex2 = c.is_ascii_hexdigit();
            let is_hex4 = is_hex2 || is_bin;
            self.pos += 1;
            if c == b'_' {
                continue;
            }
            if in_data && !is_hex4 {
                self.pos -= 1; // ungetc
                let a = self.addr;
                self.last_fresh = std::mem::take(&mut self.fresh);
                self.addr = if self.descending {
                    a.wrapping_sub(1)
                } else {
                    a.wrapping_add(1)
                };
                return Ok(Some((a, value, self.line)));
            }
            if c == b'\n' {
                self.line += 1;
                ignore_eol = false;
                reading_addr = false;
            } else if matches!(c, b'\t' | b' ' | b'\r' | 0x0c) {
                reading_addr = false;
            } else if ignore_comment && last == b'*' && c == b'/' {
                ignore_comment = false;
                reading_addr = false;
            } else if !ignore_eol && !ignore_comment {
                if last == b'/' && c == b'*' {
                    ignore_comment = true;
                } else if last == b'/' && c == b'/' {
                    ignore_eol = true;
                } else if c == b'/' {
                } else if c == b'#' {
                    ignore_eol = true;
                } else if c == b'@' {
                    reading_addr = true;
                    self.any_addr = true;
                    self.fresh = true;
                    self.addr = 0;
                } else if reading_addr && is_hex2 {
                    let d = u64::from((c.to_ascii_lowercase() as char).to_digit(16).unwrap_or(0));
                    self.addr = (self.addr << 4).wrapping_add(d);
                } else if reading_addr && is_hex4 {
                    return Err("$readmem address contains 4-state characters");
                } else if is_hex4 {
                    in_data = true;
                    value.push(c as char);
                    if !self.hex && !is_bin {
                        return Err("$readmemb (binary) file contains hex characters");
                    }
                } else {
                    return Err("$readmem file syntax error");
                }
            }
            last = c;
        }
        let before_end = if self.descending {
            self.addr >= self.end
        } else {
            self.addr <= self.end
        };
        if self.end != u64::MAX && before_end && !self.any_addr {
            self.warning = Some((
                self.line,
                "$readmem file ended before specified final address (IEEE 1800-2023 21.4)",
            ));
        }
        self.last_fresh = in_data && std::mem::take(&mut self.fresh);
        Ok(if in_data {
            Some((self.addr, value, self.line))
        } else {
            None
        })
    }
}

/// Append the bits of a value to a stream (integral values, arrays, structs, strings).
fn stream_flatten(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Bits(b) => {
            let known: Vec<u64> = b
                .val_plane()
                .iter()
                .enumerate()
                .map(|(i, w)| w & !b.unk_plane().get(i).copied().unwrap_or(0))
                .collect();
            carcilator_rt::stream::push_bits(out, &known, b.width());
        }
        Value::Array(a) => a.iter().for_each(|x| stream_flatten(x, out)),
        Value::Str(s) => carcilator_rt::stream::push_bytes(out, s),
        _ => {}
    }
}

fn nest_value(n: &carcilator_rt::stream::Nest, w: u32) -> Value {
    match n {
        carcilator_rt::stream::Nest::Leaf(l) => Value::Bits(BitVec::from_planes(w, l, &[])),
        carcilator_rt::stream::Nest::Arr(v) => {
            Value::Array(v.iter().map(|x| nest_value(x, w)).collect())
        }
    }
}
