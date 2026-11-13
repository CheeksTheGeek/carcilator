// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Waveform tracing of natively generated models.
//!
//! The generator (`carc-codegen-native/src/trace.rs`) emits one [`Table`] per design: the
//! scopes, signal declarations and a typed getter per signal, all decided at generation time
//! (`--trace-depth`, `--trace-max-width`, ... are applied there). The table is used twice:
//! [`Table::declare`] registers every scope and signal with a [`Tracer`] once (the
//! `V3TraceDecl` / `traceInit` half of Verilator), and [`Table::dump`] reads every traced
//! signal and hands it to the tracer, which emits only the changes (the `chg*` half).
//!
//! A model built without tracing has no table and pays nothing: `trace_dump` is the trait's
//! empty default.
//!
//! Departure: Verilator generates per-signal `chg` code over the C++ model layout; here the
//! getters are plain function pointers over the generated `World`.

use crate::native::bitvec::BitVec;
pub use carcilator_trace::lrm::{Req, Sampled};
pub use carcilator_trace::{
    Backend, EnumDecl, Form, PrefixType, SigDecl, SigDirection, SigKind, SigType, Tracer,
};

/// Fill `out` (little-endian 32-bit words) with the two-state value of `b`: unknown bits read
/// as 0, as Verilator's two-state model does.
pub fn put_bits(b: &BitVec, out: &mut [u32]) {
    let (val, unk) = (b.val_plane(), b.unk_plane());
    for (i, o) in out.iter_mut().enumerate() {
        let limb = i / 2;
        let v = val.get(limb).copied().unwrap_or(0) & !unk.get(limb).copied().unwrap_or(0);
        *o = (v >> (32 * (i % 2))) as u32;
    }
}

/// Fill `out` with bits `lsb..lsb+width` of `b` (a member of a packed struct), unknown bits as 0.
pub fn put_slice(b: &BitVec, lsb: u32, width: u32, out: &mut [u32]) {
    let (val, unk) = (b.val_plane(), b.unk_plane());
    let bit = |i: u32| -> u32 {
        let (l, o) = ((i / 64) as usize, i % 64);
        let v = val.get(l).copied().unwrap_or(0) & !unk.get(l).copied().unwrap_or(0);
        ((v >> o) & 1) as u32
    };
    for (w, o) in out.iter_mut().enumerate() {
        let mut x = 0u32;
        for k in 0..32u32 {
            let i = w as u32 * 32 + k;
            if i < width {
                x |= bit(lsb + i) << k;
            }
        }
        *o = x;
    }
}

/// Fill `out` with the bit pattern of a real.
pub fn put_real(r: &f64, out: &mut [u32]) {
    let b = r.to_bits();
    out[0] = b as u32;
    if let Some(o) = out.get_mut(1) {
        *o = (b >> 32) as u32;
    }
}

/// One entry of the declaration walk.
pub enum Item<W> {
    /// `pushPrefix`.
    Push {
        name: String,
        ty: PrefixType,
        left: i32,
        right: i32,
    },
    /// `popPrefix`.
    Pop,
    /// `declDTypeEnum`.
    Enum(EnumDecl),
    /// A signal. `get` is `None` for an alias of a code declared (and read) elsewhere.
    Sig {
        decl: SigDecl,
        get: Option<fn(&W, &mut [u32])>,
    },
}

/// The traced signals of one model over world type `W`.
pub struct Table<W> {
    pub items: Vec<Item<W>>,
}

impl<W> Default for Table<W> {
    fn default() -> Self {
        Table { items: Vec::new() }
    }
}

impl<W> Table<W> {
    /// `pushPrefix` (a scope).
    pub fn push(&mut self, name: &str, ty: PrefixType, left: i32, right: i32) {
        self.items.push(Item::Push {
            name: name.to_string(),
            ty,
            left,
            right,
        });
    }

    /// `popPrefix`.
    pub fn pop(&mut self) {
        self.items.push(Item::Pop);
    }

    /// A signal declaration; `get` reads it (`None`: alias of an already read code).
    #[allow(clippy::too_many_arguments)]
    pub fn sig(
        &mut self,
        code: u32,
        name: &str,
        form: Form,
        msb: i32,
        lsb: i32,
        kind: SigKind,
        dir: SigDirection,
        ty: SigType,
        array: Option<i32>,
        get: Option<fn(&W, &mut [u32])>,
    ) {
        let mut decl = SigDecl::new(code, name, form, msb, lsb);
        decl.kind = kind;
        decl.dir = dir;
        decl.ty = ty;
        decl.array = array;
        self.items.push(Item::Sig { decl, get });
    }

    /// Declare every scope and signal (the tracer must be `open`).
    pub fn declare<B: Backend>(&self, tracer: &mut Tracer<B>) {
        for it in &self.items {
            match it {
                Item::Push {
                    name,
                    ty,
                    left,
                    right,
                } => tracer.push_prefix_lr(name, *ty, *left, *right),
                Item::Pop => tracer.pop_prefix(),
                Item::Enum(e) => tracer.declare_enum(e),
                Item::Sig { decl, .. } => {
                    tracer.declare(decl);
                }
            }
        }
        tracer.end_decls();
    }

    /// Hand the current value of every signal to the tracer (inside a `set_time` step).
    pub fn dump<B: Backend>(&self, tracer: &mut Tracer<B>, w: &W) {
        let mut buf = [0u32; 8];
        let mut big: Vec<u32> = Vec::new();
        for it in &self.items {
            let Item::Sig {
                decl,
                get: Some(get),
            } = it
            else {
                continue;
            };
            let n = decl.code_span() as usize;
            let out: &mut [u32] = if n <= buf.len() {
                &mut buf[..n]
            } else {
                big.clear();
                big.resize(n, 0);
                &mut big
            };
            get(w, out);
            tracer.change(decl.code, out);
        }
    }
}

/// The four-state planes of `b` for the clause 21.7 dumper ([`carcilator_trace::lrm`]).
pub fn put4(b: &BitVec, s: &mut carcilator_trace::lrm::Sampled) {
    s.val.clear();
    s.val.extend_from_slice(b.val_plane());
    s.unk.clear();
    s.unk.extend_from_slice(b.unk_plane());
}

/// A real for the clause 21.7 dumper.
pub fn put4_real(r: &f64, s: &mut carcilator_trace::lrm::Sampled) {
    s.real = *r;
}

/// An event for the clause 21.7 dumper.
pub fn put4_event(v: &super::dynv::Value, s: &mut carcilator_trace::lrm::Sampled) {
    if let super::dynv::Value::Event { count, .. } = v {
        s.count = *count;
    }
}

/// The variables of a model a clause 21.7 `$dumpvars` can select: the scope tree and one getter
/// per variable, in the order the dumper's items list them (`carc_ir::lrm_walk`).
pub struct LrmTable<W> {
    pub items: Vec<carcilator_trace::lrm::LrmItem>,
    pub get: Vec<fn(&W, &mut carcilator_trace::lrm::Sampled)>,
}

impl<W> Default for LrmTable<W> {
    fn default() -> Self {
        LrmTable {
            items: Vec::new(),
            get: Vec::new(),
        }
    }
}

impl<W> LrmTable<W> {
    /// `$scope module <name>`.
    pub fn push(&mut self, name: &str, kind: &str) {
        self.items.push(carcilator_trace::lrm::LrmItem::Push {
            name: name.to_string(),
            ty: if kind == "begin" {
                carcilator_trace::lrm::ScopeType::Begin
            } else {
                carcilator_trace::lrm::ScopeType::Module
            },
        });
    }

    /// `$upscope`.
    pub fn pop(&mut self) {
        self.items.push(carcilator_trace::lrm::LrmItem::Pop);
    }

    /// One variable: `ty` is the VCD `var_type` keyword.
    pub fn var(
        &mut self,
        name: &str,
        ty: &str,
        real: bool,
        width: u32,
        range: Option<(i32, i32)>,
        get: fn(&W, &mut carcilator_trace::lrm::Sampled),
    ) {
        use carcilator_trace::lrm::{LrmItem, LrmVar, ValKind, VarType};
        let ty = match ty {
            "event" => VarType::Event,
            "integer" => VarType::Integer,
            "parameter" => VarType::Parameter,
            "real" => VarType::Real,
            "realtime" => VarType::Realtime,
            "supply0" => VarType::Supply0,
            "supply1" => VarType::Supply1,
            "time" => VarType::Time,
            "tri" => VarType::Tri,
            "triand" => VarType::Triand,
            "trior" => VarType::Trior,
            "trireg" => VarType::Trireg,
            "tri0" => VarType::Tri0,
            "tri1" => VarType::Tri1,
            "wand" => VarType::Wand,
            "wire" => VarType::Wire,
            "wor" => VarType::Wor,
            _ => VarType::Reg,
        };
        self.items.push(LrmItem::Var(LrmVar {
            name: name.to_string(),
            ty,
            kind: if real {
                ValKind::Real
            } else if ty == VarType::Event {
                ValKind::Event
            } else {
                ValKind::Bits
            },
            width,
            range,
            port: None,
        }));
        self.get.push(get);
    }

    /// Mark the variable declared last as a port (`dir`: 0 input, 1 output, 2 inout).
    pub fn port(&mut self, dir: u8) {
        if let Some(carcilator_trace::lrm::LrmItem::Var(v)) = self.items.last_mut() {
            v.port = Some(dir);
        }
    }
}

/// The waveform format of a model-internal dumper (`--trace` / `--trace-vcd` / `--trace-fst` /
/// `--trace-saif`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// `VerilatedVcdC`.
    Vcd,
    /// `VerilatedFstC`.
    Fst,
    /// `VerilatedSaifC`.
    Saif,
}

type BufFile = std::io::BufWriter<std::fs::File>;

enum Inner {
    Vcd(Tracer<carcilator_trace::vcd::VcdWriter<BufFile>>),
    Fst(Box<Tracer<carcilator_trace::fst::FstWriter<std::fs::File>>>),
    Saif(Tracer<carcilator_trace::saif::SaifWriter<BufFile>>),
}

/// The model-internal dumper `$dumpvars` opens (`Vtop__Syms::_traceDumpOpen`): one
/// [`Tracer`] on the file `$dumpfile` named, fed from the model's [`Table`] at the end of each
/// time step. It is the same tracer, the same table and the same call order as a
/// [`TraceFile`](crate::model::TraceFile) a testbench attaches: `open`, declare, then
/// `set_time` + dump per step.
pub struct Dumper<W: 'static> {
    table: &'static Table<W>,
    inner: Option<Inner>,
}

impl<W: 'static> Dumper<W> {
    /// Open `path` in `format` and declare `table`'s signals. `unit` and `precision` are the
    /// context's powers of ten (the `$timescale` and the unit of the dump times).
    pub fn open(
        table: &'static Table<W>,
        format: Format,
        path: &str,
        unit: i32,
        precision: i32,
    ) -> std::io::Result<Self> {
        let create = || std::fs::File::create(path);
        let buf = || create().map(std::io::BufWriter::new);
        let (u, p) = (
            crate::model::pow10_string(unit),
            crate::model::pow10_string(precision),
        );
        fn start<B: Backend, W>(mut t: Tracer<B>, table: &Table<W>, u: &str, p: &str) -> Tracer<B> {
            t.set_time_unit(u);
            t.set_time_resolution(p);
            t.open();
            table.declare(&mut t);
            t
        }
        let inner = match format {
            Format::Vcd => Inner::Vcd(start(
                Tracer::new(carcilator_trace::vcd::VcdWriter::new(buf()?)),
                table,
                &u,
                &p,
            )),
            Format::Fst => Inner::Fst(Box::new(start(
                Tracer::new(carcilator_trace::fst::FstWriter::new(create()?)),
                table,
                &u,
                &p,
            ))),
            Format::Saif => Inner::Saif(start(
                Tracer::new(carcilator_trace::saif::SaifWriter::new(buf()?)),
                table,
                &u,
                &p,
            )),
        };
        Ok(Dumper {
            table,
            inner: Some(inner),
        })
    }

    /// `dump(time)`: write what changed since the last step.
    pub fn dump(&mut self, w: &W, time: u64) {
        fn step<B: Backend, W>(t: &mut Tracer<B>, table: &Table<W>, w: &W, time: u64) {
            t.set_time(time);
            table.dump(t, w);
        }
        match &mut self.inner {
            Some(Inner::Vcd(t)) => step(t, self.table, w, time),
            Some(Inner::Fst(t)) => step(t, self.table, w, time),
            Some(Inner::Saif(t)) => step(t, self.table, w, time),
            None => {}
        }
    }

    /// `close()`: flush and finish the file (also done on drop).
    pub fn close(&mut self) {
        let r = match self.inner.take() {
            Some(Inner::Vcd(mut t)) => t.close(),
            Some(Inner::Fst(mut t)) => t.close(),
            Some(Inner::Saif(mut t)) => t.close(),
            None => Ok(()),
        };
        if let Err(e) = r {
            eprintln!("%Error: trace write failed: {e}");
        }
    }
}

impl<W: 'static> Drop for Dumper<W> {
    fn drop(&mut self) {
        self.close();
    }
}
