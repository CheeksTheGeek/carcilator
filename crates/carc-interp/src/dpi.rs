// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI-C call path (LRM 35 and Annex H, `svdpi.h` layouts).
//!
//! The interpreter does not call C itself (`#![forbid(unsafe_code)]`). It converts the CIR values of
//! a call to [`DpiArg`]s, whose layouts are those of `svdpi.h`, and hands them to a [`DpiHost`].
//! The `carc-dpi` crate provides a host that `dlopen`s a shared object and calls through the
//! platform C ABI; tests use a plain Rust host.

use crate::bitvec::BitVec;
use crate::interp::*;
use crate::sched::Outcome;
use crate::value::*;
use carc_ir::*;
use carcilator_rt::cspec::{CSpec, Leaf};

/// One DPI argument in its C representation.
#[derive(Clone, Debug, PartialEq)]
pub enum DpiArg {
    /// `byte`, `shortint`, `int`, `longint`: `width` is 8, 16, 32 or 64. The value is sign-extended
    /// (`signed`) or zero-extended.
    Int {
        width: u32,
        signed: bool,
        value: i64,
    },
    /// `svBit` (a one-bit two-state value): 0 or 1.
    Bit(u8),
    /// `svLogic` (a one-bit four-state value): 0, 1, 2 (`z`) or 3 (`x`).
    Logic(u8),
    /// `svBitVecVal[(width+31)/32]`: 32-bit words, least significant word first.
    BitVec { width: u32, words: Vec<u32> },
    /// `svLogicVecVal[(width+31)/32]`: `[aval, bval]` pairs, least significant word first. Per bit
    /// `(bval, aval)` is 00 for 0, 01 for 1, 10 for z and 11 for x.
    LogicVec { width: u32, words: Vec<[u32; 2]> },
    /// `real` (`double`).
    Real(f64),
    /// `shortreal` (`float`).
    ShortReal(f32),
    /// `string` (`const char*`), without the terminating NUL.
    Str(Vec<u8>),
    /// `chandle` (`void*`).
    Chandle(u64),
    /// An unpacked structure or fixed-size unpacked array (LRM H.7.8): the C-layout image the callee
    /// gets a pointer to, and `spec`, the text form of its C type (`carcilator_rt::cspec`).
    Mem { spec: String, bytes: Vec<u8> },
    /// An actual argument bound to an open array formal (`svOpenArrayHandle`, LRM H.12): the
    /// unpacked bounds of the actual (`(left, right)`, outermost first), the bit width of an
    /// element, and every element in storage order (leftmost of each dimension first). The host
    /// builds the handle over a C-layout copy.
    Open {
        dims: Vec<(i32, i32)>,
        ent_bits: u32,
        real: bool,
        leaves: Vec<Leaf>,
    },
}

/// Calls from C back into SystemVerilog (`export "DPI-C"`).
pub trait DpiExports {
    /// Call the exported function `name`. `Output`/`Inout` arguments are updated in place.
    fn call_export(&mut self, name: &str, args: &mut [DpiArg]) -> Result<Option<DpiArg>, String>;

    /// Hierarchical name and time unit (power of ten) of every instance, indexed by instance
    /// number: the DPI scopes (`svGetScopeFromName`).
    fn scopes(&self) -> Vec<(String, i8)> {
        Vec::new()
    }

    /// The instance number of the `context` import being called (`svGetScope`), if it is one.
    fn context_scope(&self) -> Option<usize> {
        None
    }

    /// File and line of the SystemVerilog call of the `context` import being run
    /// (`svGetCallerInfo`).
    fn caller_info(&self) -> Option<(String, i32)> {
        None
    }

    /// [`Self::call_export`] with the scope chosen by `svSetScope` (an instance number).
    fn call_export_in(
        &mut self,
        scope: Option<usize>,
        name: &str,
        args: &mut [DpiArg],
    ) -> Result<Option<DpiArg>, String> {
        let _ = scope;
        self.call_export(name, args)
    }
}

/// What a host needs to know about the import being called besides its arguments.
#[derive(Clone, Debug)]
pub struct DpiSig {
    /// Direction of each argument.
    pub dirs: Vec<ArgDir>,
    /// A default value of the return type (its variant says how to read the C return value), or
    /// `None` for `void`.
    pub ret: Option<DpiArg>,
}

/// The C side of a simulation.
pub trait DpiHost {
    /// Call the imported function `name`. `Output`/`Inout` arguments are updated in place.
    /// `exports` lets a `context` import call exported functions while it runs.
    fn call(
        &mut self,
        name: &str,
        sig: &DpiSig,
        args: &mut [DpiArg],
        exports: &mut dyn DpiExports,
    ) -> Result<Option<DpiArg>, String>;
}

/// The words of a vector in `svBitVecVal` order.
fn words32(b: &BitVec, plane: impl Fn(usize) -> u64) -> Vec<u32> {
    let _ = b;
    let n = b.width().div_ceil(32) as usize;
    (0..n)
        .map(|i| (plane(i / 2) >> (32 * (i % 2))) as u32)
        .collect()
}

/// Convert a value of type `ty` to its DPI representation.
pub fn to_dpi(types: &TypeTable, ty: TypeId, v: &Value) -> Result<DpiArg, String> {
    Ok(match (types.get(ty), v) {
        (Type::Real(RealKind::ShortReal), Value::Real(r)) => DpiArg::ShortReal(*r as f32),
        (Type::Real(_), Value::Real(r)) => DpiArg::Real(*r),
        (Type::String, Value::Str(s)) => DpiArg::Str(s.clone()),
        (Type::Chandle, Value::Bits(b)) => DpiArg::Chandle(b.to_u64().unwrap_or(0)),
        (Type::Chandle, _) => DpiArg::Chandle(0),
        (Type::Enum { base, .. }, v) => return to_dpi(types, *base, v),
        (Type::Bits { .. }, Value::Bits(b)) => {
            let info = types.bits_info(ty).ok_or("DPI: not a vector type")?;
            let (w, signed, four) = (info.width, info.signed, info.four_state);
            match (four, w) {
                (false, 1) => DpiArg::Bit(u8::from(b.val_plane()[0] & 1 == 1)),
                (true, 1) => {
                    let (a, bv) = (b.val_plane()[0] ^ b.unk_plane()[0], b.unk_plane()[0]);
                    DpiArg::Logic((a & 1) as u8 | (((bv & 1) as u8) << 1))
                }
                (false, 8 | 16 | 32 | 64) if signed => DpiArg::Int {
                    width: w,
                    signed,
                    value: b.to_i64(true).unwrap_or(0),
                },
                (false, _) => DpiArg::BitVec {
                    width: w,
                    words: words32(b, |i| b.val_plane()[i]),
                },
                (true, _) => {
                    let (v, u) = (b.val_plane(), b.unk_plane());
                    let a = words32(b, |i| v[i] ^ u[i]);
                    let bv = words32(b, |i| u[i]);
                    DpiArg::LogicVec {
                        width: w,
                        words: a.into_iter().zip(bv).map(|(a, b)| [a, b]).collect(),
                    }
                }
            }
        }
        (Type::Struct { .. } | Type::Unpacked { .. }, v @ Value::Array(_)) => {
            let spec = types.dpi_cspec(ty)?;
            let mut leaves = Vec::new();
            flatten(types, ty, v, &mut leaves)?;
            let bytes = CSpec::parse(&spec)?.encode(&mut leaves.into_iter());
            DpiArg::Mem { spec, bytes }
        }
        (t, v) => return Err(format!("DPI: cannot pass {t:?} / {v:?}")),
    })
}

/// The scalars of `v` (of type `ty`) in storage order.
fn flatten(types: &TypeTable, ty: TypeId, v: &Value, out: &mut Vec<Leaf>) -> Result<(), String> {
    match (types.get(ty), v) {
        (Type::Enum { base, .. }, v) => flatten(types, *base, v, out)?,
        (Type::Unpacked { elem, .. }, Value::Array(a)) => {
            for e in a {
                flatten(types, *elem, e, out)?;
            }
        }
        (Type::Struct { fields }, Value::Array(a)) => {
            for ((_, t), e) in fields.iter().zip(a) {
                flatten(types, *t, e, out)?;
            }
        }
        (Type::Real(_), Value::Real(r)) => out.push(Leaf::Real(*r)),
        (Type::Bits { .. } | Type::Chandle, Value::Bits(b)) => out.push(Leaf::Bits {
            width: b.width(),
            val: b.val_plane().to_vec(),
            unk: b.unk_plane().to_vec(),
        }),
        (t, v) => {
            return Err(format!(
                "DPI: cannot pass {t:?} / {v:?} inside an aggregate"
            ));
        }
    }
    Ok(())
}

/// Rebuild a value of type `ty` from the scalars `it` yields in storage order.
fn unflatten(
    types: &TypeTable,
    ty: TypeId,
    it: &mut dyn Iterator<Item = Leaf>,
) -> Result<Value, String> {
    Ok(match types.get(ty) {
        Type::Enum { base, .. } => unflatten(types, *base, it)?,
        Type::Unpacked { elem, range } => Value::Array(
            (0..range.len())
                .map(|_| unflatten(types, *elem, it))
                .collect::<Result<_, _>>()?,
        ),
        Type::Struct { fields } => Value::Array(
            fields
                .iter()
                .map(|(_, t)| unflatten(types, *t, it))
                .collect::<Result<_, _>>()?,
        ),
        Type::Real(_) => match it.next() {
            Some(Leaf::Real(r)) => Value::Real(r),
            _ => return Err("DPI: aggregate image has no real here".into()),
        },
        Type::Bits { .. } | Type::Chandle => {
            let Some(Leaf::Bits { width, val, unk }) = it.next() else {
                return Err("DPI: aggregate image has no vector here".into());
            };
            let b = BitVec::from_planes(width, &val, &unk);
            match types.bits_info(ty) {
                Some(i) => Value::Bits(coerce_bits(b, i.width, i.four_state)),
                None => Value::Bits(b),
            }
        }
        t => return Err(format!("DPI: cannot convert an aggregate image to {t:?}")),
    })
}

/// Like [`to_dpi`], but with the C class the SystemVerilog declaration gave (`int unsigned` and
/// `bit [31:0]` are one CIR type; `logic` may be two-state in the CIR). [`DpiC::Other`] and
/// [`DpiC::Void`] defer to the CIR type.
pub fn to_dpi_c(types: &TypeTable, ty: TypeId, class: DpiC, v: &Value) -> Result<DpiArg, String> {
    // The elaborator lowers `shortreal` to the `real` CIR type; only the declared class says float.
    if let (Type::Real(_), DpiC::ShortReal, Value::Real(r)) = (types.get(ty), class, v) {
        return Ok(DpiArg::ShortReal(*r as f32));
    }
    let (Type::Bits { .. }, Value::Bits(b)) = (types.get(ty), v) else {
        return to_dpi(types, ty, v);
    };
    let w = b.width();
    let (val, unk) = (b.val_plane(), b.unk_plane());
    Ok(match class {
        DpiC::Int { bits, unsigned } => DpiArg::Int {
            width: u32::from(bits),
            signed: !unsigned,
            value: if unsigned {
                b.to_u64().unwrap_or(0) as i64
            } else {
                b.to_i64(true).unwrap_or(0)
            },
        },
        // A `chandle` is a 64-bit vector in the CIR; C sees a pointer.
        DpiC::Chandle => DpiArg::Chandle(b.to_u64().unwrap_or(0)),
        DpiC::Bit => DpiArg::Bit(u8::from(val[0] & 1 == 1 && unk[0] & 1 == 0)),
        DpiC::Logic => {
            let (a, bv) = (val[0] ^ unk[0], unk[0]);
            DpiArg::Logic((a & 1) as u8 | (((bv & 1) as u8) << 1))
        }
        DpiC::BitVec => DpiArg::BitVec {
            width: w,
            words: words32(b, |i| val[i] & !unk[i]),
        },
        DpiC::LogicVec => {
            let a = words32(b, |i| val[i] ^ unk[i]);
            let bv = words32(b, |i| unk[i]);
            DpiArg::LogicVec {
                width: w,
                words: a.into_iter().zip(bv).map(|(a, b)| [a, b]).collect(),
            }
        }
        _ => return to_dpi(types, ty, v),
    })
}

fn from_words(width: u32, a: impl Fn(usize) -> u32, b: impl Fn(usize) -> u32) -> BitVec {
    let n = width.div_ceil(64) as usize;
    let limb =
        |f: &dyn Fn(usize) -> u32, i: usize| u64::from(f(2 * i)) | (u64::from(f(2 * i + 1)) << 32);
    let (mut v, mut u) = (Vec::new(), Vec::new());
    for i in 0..n {
        let (aa, bb) = (limb(&a, i), limb(&b, i));
        v.push(aa ^ bb);
        u.push(bb);
    }
    BitVec::from_planes(width, &v, &u)
}

/// Convert a DPI argument back to a value of type `ty`.
pub fn from_dpi(types: &TypeTable, ty: TypeId, a: &DpiArg) -> Result<Value, String> {
    Ok(match (types.get(ty), a) {
        (Type::Real(_), DpiArg::Real(r)) => Value::Real(*r),
        (Type::Real(_), DpiArg::ShortReal(r)) => Value::Real(f64::from(*r)),
        (Type::String, DpiArg::Str(s)) => Value::Str(s.clone()),
        (Type::Chandle, DpiArg::Chandle(p)) => Value::Bits(BitVec::from_u64(64, *p)),
        (Type::Enum { base, .. }, a) => return from_dpi(types, *base, a),
        (Type::Bits { .. }, a) => {
            let info = types.bits_info(ty).ok_or("DPI: not a vector type")?;
            let w = info.width;
            let b = match a {
                DpiArg::Int { value, .. } => BitVec::from_i64(w, *value),
                DpiArg::Chandle(p) => BitVec::from_u64(w, *p),
                DpiArg::Bit(x) => BitVec::from_u64(w, u64::from(*x & 1)),
                DpiArg::Logic(x) => {
                    let (aa, bb) = (u64::from(*x & 1), u64::from((*x >> 1) & 1));
                    BitVec::from_planes(w, &[aa ^ bb], &[bb])
                }
                DpiArg::BitVec { words, .. } => {
                    from_words(w, |i| words.get(i).copied().unwrap_or(0), |_| 0)
                }
                DpiArg::LogicVec { words, .. } => from_words(
                    w,
                    |i| words.get(i).map_or(0, |p| p[0]),
                    |i| words.get(i).map_or(0, |p| p[1]),
                ),
                other => return Err(format!("DPI: cannot convert {other:?} to a vector")),
            };
            Value::Bits(coerce_bits(b, w, info.four_state))
        }
        (Type::Struct { .. } | Type::Unpacked { .. }, DpiArg::Mem { spec, bytes }) => {
            let leaves = CSpec::parse(spec)?.decode(bytes);
            unflatten(types, ty, &mut leaves.into_iter())?
        }
        (t, a) => return Err(format!("DPI: cannot convert {a:?} to {t:?}")),
    })
}

/// `DpiArg::Open` for the actual argument `v` of type `ty` bound to an open array formal. The
/// shape mirrors the native generator (`open_spec`): every unpacked dimension is one entry of
/// `dims` (a dynamic array or queue is `0 .. len - 1`), a packed vector is one element.
pub fn open_arg(types: &TypeTable, ty: TypeId, v: &Value) -> Result<DpiArg, String> {
    let (mut dims, mut t, mut cur) = (Vec::new(), ty, v);
    loop {
        match (types.get(t), cur) {
            (Type::Unpacked { elem, range }, Value::Array(a)) => {
                dims.push((range.left, range.right));
                t = *elem;
                match a.first() {
                    Some(f) => cur = f,
                    None => break,
                }
            }
            (Type::Dynamic { elem } | Type::Queue { elem, .. }, Value::Array(a)) => {
                dims.push((0, a.len() as i32 - 1));
                t = *elem;
                match a.first() {
                    Some(f) => cur = f,
                    None => break,
                }
            }
            _ => break,
        }
    }
    let (ent_bits, real) = match types.get(t) {
        Type::Real(_) => (64, true),
        _ => (
            types
                .bits_info(t)
                .ok_or("DPI: open array of a non-integral element type")?
                .width,
            false,
        ),
    };
    let mut leaves = Vec::new();
    flatten_open(v, &mut leaves);
    Ok(DpiArg::Open {
        dims,
        ent_bits,
        real,
        leaves,
    })
}

fn flatten_open(v: &Value, out: &mut Vec<Leaf>) {
    match v {
        Value::Array(a) => a.iter().for_each(|e| flatten_open(e, out)),
        Value::Bits(b) => out.push(Leaf::Bits {
            width: b.width(),
            val: b.val_plane().to_vec(),
            unk: b.unk_plane().to_vec(),
        }),
        Value::Real(r) => out.push(Leaf::Real(*r)),
        _ => {}
    }
}

/// Copy the elements an open array handle held after the call back into `v` (same shape).
fn unflatten_open(v: &mut Value, it: &mut dyn Iterator<Item = Leaf>) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(|e| unflatten_open(e, it)),
        Value::Bits(b) => {
            if let Some(Leaf::Bits { val, unk, .. }) = it.next() {
                *b = BitVec::from_planes(b.width(), &val, &unk);
            }
        }
        Value::Real(r) => {
            if let Some(Leaf::Real(x)) = it.next() {
                *r = x;
            }
        }
        _ => {}
    }
}

struct ExportCtx<'a, 'd> {
    it: &'a mut Interp<'d>,
    /// The instance containing the import call (LRM 35.5.3: the scope a context import runs in).
    scope: InstId,
    /// The import is declared `context`.
    context: bool,
    /// Where the import was called.
    loc: (String, i32),
}

impl DpiExports for ExportCtx<'_, '_> {
    fn call_export(&mut self, name: &str, args: &mut [DpiArg]) -> Result<Option<DpiArg>, String> {
        self.it.call_export(self.scope, name, args)
    }

    fn scopes(&self) -> Vec<(String, i8)> {
        self.it.dpi_scopes()
    }

    fn context_scope(&self) -> Option<usize> {
        self.context.then(|| self.scope.index())
    }

    fn caller_info(&self) -> Option<(String, i32)> {
        Some(self.loc.clone())
    }

    fn call_export_in(
        &mut self,
        scope: Option<usize>,
        name: &str,
        args: &mut [DpiArg],
    ) -> Result<Option<DpiArg>, String> {
        let at = scope
            .filter(|&i| i < self.it.d.insts.len())
            .map_or(self.scope, InstId::new);
        self.it.call_export(at, name, args)
    }
}

impl<'d> Interp<'d> {
    /// Install the C side. Without one, any DPI import call ends the run with an error.
    pub fn set_dpi_host(&mut self, host: Box<dyn DpiHost + 'd>) {
        self.dpi = Some(host);
    }

    /// The DPI scopes: every instance's hierarchical name (under the model name, `top` by
    /// default) and time unit, by instance number.
    pub(crate) fn dpi_scopes(&self) -> Vec<(String, i8)> {
        self.d
            .insts
            .iter_enumerated()
            .map(|(id, _)| {
                let (_, mut name) = self.scope_names(id);
                if self.opts.top_name.is_none() {
                    name.insert_str(0, "top.");
                }
                (name, self.d.defs[self.d.insts[id].def].time_unit.0)
            })
            .collect()
    }

    /// Run the combinational processes (continuous assignments, `always_comb`) that a store made
    /// by an export woke, so the C caller and the SV code that continues after the import see
    /// the settled values, as in Verilator where such connections are the same variable.
    fn settle_comb(&mut self) -> Result<(), String> {
        loop {
            let pos = self.regions.active.iter().position(|it| match it {
                Item::Run(tid, g) => {
                    self.meta[*tid].run_gen == *g
                        && !self.meta[*tid].running
                        && self.meta[*tid]
                            .proc_info
                            .as_ref()
                            .is_some_and(|p| p.kind == ProcKindX::Comb)
                }
                _ => false,
            });
            let Some(pos) = pos else { return Ok(()) };
            if let Some(Item::Run(tid, _)) = self.regions.active.remove(pos) {
                self.run_thread(tid)?;
            }
        }
    }

    /// Call the exported SV function `name` from C.
    pub(crate) fn call_export(
        &mut self,
        scope: InstId,
        name: &str,
        args: &mut [DpiArg],
    ) -> Result<Option<DpiArg>, String> {
        let d = self.d;
        // Every export of this C name (one per defining module, and a parameterised module is
        // one definition per parameter set): the one defined by the nearest enclosing instance
        // of the scope the callee is in.
        let exps: Vec<&carc_ir::DpiExport> = d
            .exports
            .iter()
            .filter(|e| e.c_name.as_str() == name)
            .collect();
        let Some(first) = exps.first().copied() else {
            return Err(format!("DPI: no export named {name}"));
        };
        let enclosing = {
            let mut up = Some(scope);
            let mut found = None;
            while let Some(i) = up {
                if let Some(e) = exps.iter().find(|e| e.def == Some(d.insts[i].def)) {
                    found = Some((*e, i));
                    break;
                }
                up = d.insts[i].parent;
            }
            found
        };
        let (ex, inst) = match (enclosing, first.def) {
            (Some(f), _) => f,
            // A package function, or a free export: the first top.
            (None, None) => (
                first,
                *d.tops
                    .first()
                    .ok_or_else(|| "DPI: export has no instance".to_string())?,
            ),
            (None, Some(_)) => {
                // Verilator calls an export defined in a single scope directly (flat).
                let mut all = exps.iter().flat_map(|e| {
                    d.insts
                        .iter_enumerated()
                        .filter(|(_, i)| Some(i.def) == e.def)
                        .map(move |(id, _)| (*e, id))
                });
                match (all.next(), all.next()) {
                    (Some(one), None) if exps.len() == 1 => one,
                    _ => {
                        let (_, n) = self.scope_names(scope);
                        return Err(format!(
                            "Testbench C called '{name}' but this DPI export function exists only in other scopes, not scope '{n}'"
                        ));
                    }
                }
            }
        };
        let owner = match (ex.pkg, ex.def) {
            (Some(p), _) => Owner::Pkg(p),
            (None, Some(def)) => Owner::Def(def),
            _ => return Err("DPI: export has no home".into()),
        };
        let func = self.func_of(owner, ex.func);
        let body = self.body_of(owner, func.body);
        let fr = self.fresh_frame(owner, inst, body);
        for (k, &p) in body.params.iter().enumerate() {
            let l = &body.locals[p];
            if l.dir != Some(ArgDir::Output) {
                let a = args.get(k).ok_or("DPI: too few arguments to export")?;
                fr.locals.borrow_mut()[p.index()] = from_dpi(&d.types, l.ty, a)?;
            }
        }
        let locals = fr.locals.clone();
        let mut frames = vec![fr];
        let ret = match self.exec(0, &mut frames)? {
            Outcome::Done(v) => v,
            Outcome::Suspended => return Err("DPI: exported task blocked".into()),
        };
        self.settle_comb()?;
        for (k, &p) in body.params.iter().enumerate() {
            let l = &body.locals[p];
            if matches!(l.dir, Some(ArgDir::Output | ArgDir::Inout)) && k < args.len() {
                let v = &locals.borrow()[p.index()];
                args[k] = match (&args[k], v) {
                    // a `chandle` is a 64-bit vector in the CIR; C passes a pointer
                    (DpiArg::Chandle(_), Value::Bits(b)) => {
                        DpiArg::Chandle(b.to_u64().unwrap_or(0))
                    }
                    _ => to_dpi(&d.types, l.ty, v)?,
                };
            }
        }
        if matches!(d.types.get(func.ret), Type::Void) {
            Ok(None)
        } else {
            to_dpi(&d.types, func.ret, &ret).map(Some)
        }
    }

    /// Execute a DPI import call.
    pub(crate) fn exec_dpi(
        &mut self,
        fr: &Frame<'d>,
        import: ImportId,
        args: &[Arg],
        loc: SrcLoc,
    ) -> Res<Value> {
        let d = self.d;
        let imp = &d.imports[import];
        let loc = self.fileline(loc);
        let mut host = self
            .dpi
            .take()
            .ok_or("unsupported: DPI import call (no DPI host installed or re-entrant call)")?;
        let r = self.exec_dpi_with(&mut *host, fr, imp, args, loc);
        self.dpi = Some(host);
        r
    }

    fn exec_dpi_with(
        &mut self,
        host: &mut (dyn DpiHost + 'd),
        fr: &Frame<'d>,
        imp: &'d DpiImport,
        args: &[Arg],
        loc: (String, i32),
    ) -> Res<Value> {
        let d = self.d;
        let env = fr.env();
        let class = |k: usize| imp.arg_c.get(k).copied().unwrap_or_default();
        let mut dargs = Vec::new();
        let mut outs = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let ty = *imp
                .args
                .get(k)
                .ok_or_else(|| format!("DPI call to {} passes too many arguments", imp.name))?;
            match a {
                Arg::Val(v) if class(k) == DpiC::Open => dargs.push(open_arg(
                    &d.types,
                    env.body.values[*v].ty,
                    &env.vals[v.index()],
                )?),
                Arg::Val(v) => dargs.push(to_dpi_c(&d.types, ty, class(k), &env.vals[v.index()])?),
                Arg::Place(p) if class(k) == DpiC::Open => {
                    let Some((loc, pty)) = self.resolve(&env, p)? else {
                        return Err(format!("DPI call to {}: open array place", imp.name));
                    };
                    let PTy::T(aty) = pty else {
                        return Err("DPI: open array argument bound to a raw place".into());
                    };
                    let cur = self.get_loc(&loc);
                    dargs.push(open_arg(&d.types, aty, &cur)?);
                    if imp.dirs.get(k).copied().unwrap_or(ArgDir::Output) != ArgDir::Input {
                        outs.push((k, loc, pty, ty, Some(cur)));
                    }
                }
                Arg::Place(p) => {
                    let Some((loc, pty)) = self.resolve(&env, p)? else {
                        dargs.push(to_dpi_c(
                            &d.types,
                            ty,
                            class(k),
                            &default_value(&d.types, ty, XInitial::X),
                        )?);
                        continue;
                    };
                    let dir = imp.dirs.get(k).copied().unwrap_or(ArgDir::Output);
                    let cur = if dir == ArgDir::Output {
                        default_value(&d.types, ty, XInitial::Zero)
                    } else {
                        self.get_loc(&loc)
                    };
                    dargs.push(to_dpi_c(&d.types, ty, class(k), &cur)?);
                    outs.push((k, loc, pty, ty, None));
                }
            }
        }
        let sig = DpiSig {
            dirs: (0..args.len())
                .map(|k| imp.dirs.get(k).copied().unwrap_or(ArgDir::Input))
                .collect(),
            ret: match d.types.get(imp.ret) {
                Type::Void => None,
                _ => Some(to_dpi_c(
                    &d.types,
                    imp.ret,
                    imp.ret_c,
                    &default_value(&d.types, imp.ret, XInitial::Zero),
                )?),
            },
        };
        let ret = host.call(
            imp.name.as_str(),
            &sig,
            &mut dargs,
            &mut ExportCtx {
                it: self,
                scope: fr.inst,
                context: imp.context,
                loc,
            },
        )?;
        for (k, loc, pty, ty, template) in outs {
            if let (Some(mut v), DpiArg::Open { leaves, .. }) = (template, &dargs[k]) {
                unflatten_open(&mut v, &mut leaves.clone().into_iter());
                self.store(&loc, pty, v, None);
                continue;
            }
            let v = from_dpi(&d.types, ty, &dargs[k])?;
            let v = self.widen_signed(v, ty, pty);
            self.store(&loc, pty, v, None);
        }
        match (ret, d.types.get(imp.ret)) {
            (_, Type::Void) | (None, _) => Ok(Value::Void),
            (Some(a), _) => from_dpi(&d.types, imp.ret, &a),
        }
    }
}
