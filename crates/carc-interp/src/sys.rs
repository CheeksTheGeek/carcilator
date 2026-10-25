// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! System tasks and functions, `$finish`, and the postponed region (`$strobe`, `$monitor`).

use crate::bitvec::{Bit, BitVec};
use crate::display::{FmtArg, render};
use crate::interp::*;
use crate::value::*;
use carc_ir::*;
use carcilator_rt::context::FileLine;
use std::io::Write;

impl<'d> Interp<'d> {
    pub(crate) fn fileline(&self, loc: SrcLoc) -> (String, i32) {
        (self.d.files.file_name(loc).to_string(), loc.line as i32)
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
        self.ctx
            .print_warn_error("%Error", FileLine::new(f, l), msg);
        self.ctx.print(b"Aborting...\n");
        self.ctx.got_error = true;
        self.ctx.got_finish = true;
        self.finish = Some(ExitStatus::Stop);
    }

    fn scope_names(&self, inst: InstId) -> (String, String) {
        let mut parts = Vec::new();
        let mut cur = Some(inst);
        while let Some(i) = cur {
            parts.push(self.d.insts[i].name.to_string());
            cur = self.d.insts[i].parent;
        }
        parts.reverse();
        // `%m` prints the instance path alone (the reference prints no separate module name).
        (String::new(), parts.join("."))
    }

    fn unit_of(&self, inst: InstId) -> i32 {
        i32::from(self.d.defs[self.d.insts[inst].def].time_unit.0)
    }

    fn fmt_args(&self, fr: &Frame<'d>, ids: &[ValueId]) -> Vec<FmtArg> {
        ids.iter()
            .map(|v| FmtArg {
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
        match fd {
            None | Some(1) => self.ctx.print(bytes),
            Some(2) => {
                let _ = std::io::stderr().write_all(bytes);
            }
            Some(n) => {
                if let Some(f) = self.files.get_mut(&n) {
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
            SysFn::Time | SysFn::STime => {
                let f = self.tfactor(fr.inst).max(1);
                Value::u(out_w, (self.ctx.time + f / 2) / f)
            }
            SysFn::RealTime => {
                Value::Real(self.ctx.time as f64 / self.tfactor(fr.inst).max(1) as f64)
            }
            SysFn::Random | SysFn::Urandom => Value::u(out_w, u64::from(self.ctx.random_i())),
            SysFn::UrandomRange => {
                let hi = int_arg(0).unwrap_or(0) as u32;
                let lo = int_arg(1).unwrap_or(0) as u32;
                Value::u(out_w, u64::from(self.ctx.urandom_range_i(hi, lo)))
            }
            SysFn::Finish { level } => {
                self.do_finish(vd.loc, *level, false);
                Value::Void
            }
            SysFn::Stop { level } => {
                self.do_finish(vd.loc, *level, true);
                Value::Void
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
            SysFn::OneHot => Value::bit(bit_of(fr.vals[ids[0].index()].bits()?.onehot())),
            SysFn::OneHot0 => Value::bit(bit_of(fr.vals[ids[0].index()].bits()?.onehot0())),
            SysFn::IsUnknown => Value::bit(bit_of(fr.vals[ids[0].index()].bits()?.has_unknown())),
            SysFn::Fopen => {
                let name =
                    String::from_utf8_lossy(&fr.vals[ids[0].index()].string_bytes()).into_owned();
                let mode = ids
                    .get(1)
                    .map(|v| {
                        String::from_utf8_lossy(&fr.vals[v.index()].string_bytes()).into_owned()
                    })
                    .unwrap_or_else(|| "w".into());
                let file = if mode.starts_with('r') {
                    std::fs::File::open(&name)
                } else if mode.starts_with('a') {
                    std::fs::OpenOptions::new()
                        .append(true)
                        .create(true)
                        .open(&name)
                } else {
                    std::fs::File::create(&name)
                };
                match file {
                    Ok(fh) => {
                        let n = self.next_fd;
                        self.next_fd += 1;
                        self.files.insert(n, fh);
                        Value::u(out_w, u64::from(n))
                    }
                    Err(_) => Value::u(out_w, 0),
                }
            }
            SysFn::Fclose => {
                if let Some(n) = int_arg(0) {
                    self.files.remove(&(n as u32));
                }
                Value::Void
            }
            SysFn::Fflush => {
                if let Some(n) = int_arg(0)
                    && let Some(f) = self.files.get_mut(&(n as u32))
                {
                    let _ = f.flush();
                }
                Value::Void
            }
            SysFn::ReadMem { hex } => {
                let name =
                    String::from_utf8_lossy(&fr.vals[ids[0].index()].string_bytes()).into_owned();
                let Some(Arg::Place(p)) = args.get(1) else {
                    return Err("$readmem needs a memory place".into());
                };
                self.read_mem(fr, &name, p, *hex)?;
                Value::Void
            }
            SysFn::TestPlusargs => {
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
                            let w = self.pty_width(pty);
                            let v = match conv {
                                'h' | 'x' => u64::from_str_radix(&text, 16).ok(),
                                'b' => u64::from_str_radix(&text, 2).ok(),
                                'o' => u64::from_str_radix(&text, 8).ok(),
                                's' => None,
                                _ => text.parse::<i64>().ok().map(|x| x as u64),
                            };
                            let val = if conv == 's' {
                                let mut b = BitVec::zero(w);
                                for (i, c) in text.bytes().rev().enumerate() {
                                    b.set_slice(i as i64 * 8, &BitVec::from_u64(8, u64::from(c)));
                                }
                                Value::Bits(b)
                            } else {
                                Value::Bits(BitVec::from_u64(w.max(1), v.unwrap_or(0)))
                            };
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
            SysFn::PrintTimescale => {
                let s = format!(
                    "Time scale of ({}) is {} / {}\n",
                    scope,
                    scale_str(unit),
                    scale_str(i32::from(self.d.timescale.precision.0)),
                );
                self.ctx.print(s.as_bytes());
                Value::Void
            }
            SysFn::Ignored(_) => Value::Void,
        })
    }

    fn read_mem(&mut self, fr: &Frame<'d>, name: &str, p: &Place, hex: bool) -> Res<()> {
        let text = std::fs::read_to_string(name).map_err(|e| format!("$readmem: {name}: {e}"))?;
        let Some((loc, pty)) = self.resolve(&fr.env(), p)? else {
            return Ok(());
        };
        let _ = pty;
        let mut addr = 0usize;
        let mut clean = String::new();
        for l in text.lines() {
            let l = l.split("//").next().unwrap_or("");
            clean.push_str(l);
            clean.push('\n');
        }
        // Remove /* */ comments.
        while let (Some(a), Some(b)) = (clean.find("/*"), clean.find("*/")) {
            if b < a {
                break;
            }
            clean.replace_range(a..b + 2, " ");
        }
        for tok in clean.split_whitespace() {
            if let Some(a) = tok.strip_prefix('@') {
                addr = usize::from_str_radix(a, 16)
                    .map_err(|_| format!("$readmem: bad address {tok}"))?;
                continue;
            }
            let Value::Array(items) = self.get_loc(&loc) else {
                return Err("$readmem target is not an unpacked array".into());
            };
            let Some(Value::Bits(cur)) = items.get(addr) else {
                break;
            };
            let w = cur.width();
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
                            Ok(v) => {
                                if (v >> k) & 1 == 1 {
                                    Bit::One
                                } else {
                                    Bit::Zero
                                }
                            }
                            Err(u) => u,
                        },
                    );
                }
            }
            let mut sub = loc.clone();
            sub.steps.push(Step::Elem(addr));
            self.store(&sub, PTy::Raw(w, true), Value::Bits(b), None);
            addr += 1;
        }
        Ok(())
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
            if matches!(
                vd.op,
                Op::Write { .. }
                    | Op::Call { .. }
                    | Op::SysCall(..)
                    | Op::Agg { .. }
                    | Op::New { .. }
                    | Op::Dpi(..)
                    | Op::Trigger(_)
                    | Op::NbTrigger(_)
            ) {
                continue;
            }
            if let Ok(v) = self.eval_pure(&fr.env(), vd) {
                fr.vals[vid.index()] = v;
            }
        }
    }

    pub(crate) fn postponed(&mut self) -> Res<()> {
        let strobes = std::mem::take(&mut self.strobes);
        for mut p in strobes {
            self.refresh(&mut p);
            self.print_postponed(&p);
        }
        if let Some(mut m) = self.monitor.take() {
            self.refresh(&mut m);
            let vals: Vec<Value> = m
                .args
                .iter()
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

fn scale_str(e: i32) -> String {
    let (n, u) = match e {
        0 => (1, "s"),
        -3 => (1, "ms"),
        -6 => (1, "us"),
        -9 => (1, "ns"),
        -12 => (1, "ps"),
        -15 => (1, "fs"),
        _ => (1, "s"),
    };
    format!("{n}{u}")
}
