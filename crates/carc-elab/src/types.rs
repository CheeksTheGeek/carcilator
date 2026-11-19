// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! slang types and constants to CIR types and constants.
//!
//! slang is authoritative for widths, signedness and four-stateness (`docs/lane-rules.md` 2), so
//! this module only maps: every integral type (packed arrays, packed structs, enums, `int`, ...)
//! becomes a plain `Bits` type with no view. Packed element and field offsets are computed here at
//! elaboration (see `expr.rs`), which keeps the interpreter's packed-view logic out of the path.

use carc_ir::{Const, ConstBits, Range, TypeId, TypeTable};
use std::collections::HashMap;
use sv_lang::{ConstantValue, SVInt, Type};

/// The value domain a design is elaborated in (design-v2 section 3.2).
///
/// Verilator is two-state (`V3Unknown.cpp`): `logic`/`reg`/net values are 0/1 only, and every
/// literal X/Z bit is replaced by `--x-assign` (0 by default, 1 for `--x-assign 1`) before the
/// design is simulated. `--four-state` keeps the LRM domain.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mode {
    /// LRM four-state: slang's `logic`/`reg`/net types stay four-state.
    pub four_state: bool,
    /// `--x-assign 1`: unknown literal bits become 1 instead of 0 (two-state mode only).
    pub x_ones: bool,
    /// `--x-assign unique`: an unknown literal becomes a random-valued variable.
    pub x_unique: bool,
    /// `--no-timing`: ignore `#delay` statements and assignment delays.
    pub no_timing: bool,
    /// `--no-assert`: every assertion-control query reads false.
    pub no_assert: bool,
    /// `--no-stop-fail`: assertion failures do not `$stop`.
    pub no_stop_fail: bool,
    /// `--inline-rust`: `$c`/`$cpure` text is Rust (see `ElabOptions::inline_rust`).
    pub inline_rust: bool,
    /// `--vpi`: an unknown `$name` is a user system task/function (see `ElabOptions::vpi`).
    pub vpi: bool,
    /// `%m` prefix of subroutines no instance names (see `ElabOptions::model_prefix`).
    pub model_prefix: &'static str,
    /// `--trace*` (see `ElabOptions::trace`).
    pub trace: bool,
    /// LRM 21.7 dump tasks (see `ElabOptions::dump_lrm`).
    pub dump_lrm: bool,
    /// Negative-limit option of 31.9.4 (see `ElabOptions::neg_tchk`).
    pub neg_tchk: bool,
    /// Global pulse control options (see `ElabOptions::pulse_r`).
    pub pulse_r: i64,
    pub pulse_e: i64,
    pub pulse_ondetect: Option<bool>,
    pub pulse_showcancelled: Option<bool>,
    /// Clause 20/21 LRM text rules (see `ElabOptions::lrm_sysio`).
    pub lrm_sysio: bool,
    /// LRM-strict rules where Verilator departs (see `ElabOptions::lrm_strict`).
    pub lrm_strict: bool,
    /// `always @*` runs at time 0 (see `ElabOptions::legacy_star_init`).
    pub legacy_star_init: bool,
    /// IEEE 1800-2023 16.14.1 assertion semantics (see `ElabOptions::lrm_assertions`).
    pub lrm_assertions: bool,
    /// `--coverage`: covergroups write the coverage database at the end of the run.
    pub coverage: bool,
    /// `--coverage-user`: `cover` directives run their pass action.
    pub coverage_user: bool,
    /// LRM 16.14.3 cover pass actions run (see `ElabOptions::cover_actions`).
    pub cover_actions: bool,
    /// See `ElabOptions::no_static_sva`.
    pub no_static_sva: bool,
    /// Verilator #4925: drop the connection of a packed-struct `inout` port.
    pub legacy_packed_inout: bool,
    /// `--coverage-max-bins` (see `ElabOptions::coverage_max_bins`).
    pub cov_max_bins: u32,
    /// `--coverage-merge-instances` (see `ElabOptions::coverage_merge_instances`).
    pub cov_merge: bool,
    /// Code coverage kinds (see `ElabOptions::code_cov`).
    pub code_cov: crate::codecov::CodeCov,
    /// `--timescale-override` (see `ElabOptions::time_override`).
    pub time_override: (Option<i8>, Option<i8>),
    /// Two-state mode, but the design resolves tri-state drivers (a `tri*` net, an `inout` port or
    /// a literal with a Z bit): nets and `inout` ports keep their four-state type so Z survives
    /// resolution; everything read from them is converted to two-state.
    pub nets4: bool,
    /// With `nets4`: the nets and processes that can carry Z (`crate::zset`). `None` keeps every
    /// net four-state.
    pub z: Option<&'static crate::zset::ZSet>,
    /// Static concurrent assertions the whole-design check refused: the module items, per instance
    /// (`carc_analyze::svastatic`); the instance gets a definition that lowers them with the
    /// Preponed shadows.
    pub sva_deny: Option<&'static HashMap<usize, Vec<usize>>>,
    /// The static lowering is off for the whole design (VPI can write any variable in any region).
    pub sva_off: bool,
}

impl Mode {
    /// Keep the declared four-state type of a variable of this class?
    pub(crate) fn keep4(&self, is_net_or_inout: bool) -> bool {
        self.four_state || (self.nets4 && is_net_or_inout)
    }

    /// Does the net `name` of definition `def` keep its four-state type (`nets4` mode)?
    pub(crate) fn net4(&self, def: usize, name: &str) -> bool {
        self.z
            .is_none_or(|z| z.nets.contains(&(def, name.to_string())))
    }
}

/// Map a slang type to a CIR type. `Err` carries the construct name for `%Error-UNSUPPORTED`.
/// `four` is false when four-state types are lowered to two-state ones.
/// Is `t` the type of an open array formal (`int a []`, `bit [] v`)? slang models it as an array
/// type that is neither packed, unpacked nor dynamic, printed with `$[` at each open dimension.
pub(crate) fn is_open_array(t: &Type<'_>) -> bool {
    t.is_array()
        && !t.is_unpacked_array()
        && !t.is_packed_array()
        && !t.is_dynamically_sized_array()
        && t.to_sv_string().contains("$[")
}

/// The CIR type of an open array formal (`lower_type` applies it): a `Dynamic` per open dimension around the element type
/// (the first non-open type down the element chain).
pub(crate) fn lower_open(
    types: &mut TypeTable,
    t: &Type<'_>,
    four: bool,
    cl: &crate::class::ClassTable,
) -> Result<carc_ir::TypeId, String> {
    let mut c = t.canonical();
    let mut dims = 0usize;
    while c.is_array() && c.to_sv_string().contains("$[") {
        dims += 1;
        c = c
            .element_type()
            .ok_or_else(|| "open array without element type".to_string())?
            .canonical();
    }
    let mut ty = lower_type(types, &c, four, cl)?;
    for _ in 0..dims {
        ty = types.intern(carc_ir::Type::Dynamic { elem: ty });
    }
    Ok(ty)
}

pub(crate) fn lower_type(
    types: &mut TypeTable,
    t: &Type<'_>,
    four: bool,
    cl: &crate::class::ClassTable,
) -> Result<TypeId, String> {
    if is_open_array(&t.canonical()) {
        return lower_open(types, t, four, cl);
    }
    let t = t.canonical();
    if t.is_null() {
        return Ok(types.intern(carc_ir::Type::Null));
    }
    if t.is_class() {
        return cl.type_of(&t);
    }
    if t.is_chandle() {
        // An opaque handle: 64 bits, 0 is `null` (DPI pointers fit; Verilator's `void*`).
        return Ok(types.bits(64, false, false));
    }
    if t.is_covergroup() {
        // A covergroup instance: a 1-based handle into the runtime coverage database, 0 is null.
        return Ok(types.bits(32, false, false));
    }
    if t.is_virtual_interface() {
        // A handle: 0 is null, `i + 1` the i-th instance of the interface (see `Cx::vif_*`).
        return Ok(types.bits(32, false, false));
    }
    if t.is_floating() {
        return Ok(types.real());
    }
    if t.is_string() {
        return Ok(types.string());
    }
    if t.is_event() {
        return Ok(types.event());
    }
    if t.is_chandle() {
        return Ok(types.intern(carc_ir::Type::Chandle));
    }
    if t.is_void() {
        return Ok(types.void());
    }
    if t.is_tagged_union() {
        // tag in the top bits, the widest member below (`tagged.rs`)
        let mut members = Vec::new();
        for f in t.fields() {
            let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                return Err("member without a type".into());
            };
            let cty = lower_type(types, &ft, four, cl)?;
            members.push((cty, crate::tagged::member_width(types, &ft, cty)));
        }
        return crate::tagged::layout(types, &members, true)
            .map(|(_, _, ty)| ty)
            .ok_or_else(|| "tagged union member without a fixed-size bit stream".into());
    }
    // A generic interconnect net (`interconnect n;`, IEEE 1800-2023 6.6.8) has no data type of its
    // own: it only carries the value of the nets it connects. A scalar one (the only form slang
    // lets a port connection read) is a one-bit four-state wire.
    if t.is_untyped_type() {
        return Ok(types.bits(1, false, four));
    }
    if t.is_integral() {
        let w = t.bit_width();
        if w == 0 || w > u64::from(u32::MAX) {
            return Err(format!("integral type of width {w}"));
        }
        let (signed, four_state) = (t.is_signed(), four && t.is_four_state());
        // A packed struct/union keeps its members as a view (waveform tracing expands it).
        if (t.is_struct() && !t.is_unpacked_struct()) || t.is_packed_union() {
            let mut fields = Vec::new();
            for f in t.fields() {
                let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                    break;
                };
                let Ok(fty) = lower_type(types, &ft, four, cl) else {
                    break;
                };
                fields.push(carc_ir::PackedField {
                    name: carc_ir::Symbol::new(f.name()),
                    ty: fty,
                    lsb: f.field_bit_offset() as u32,
                });
            }
            if !fields.is_empty() {
                let view = if t.is_struct() {
                    carc_ir::PackedView::Struct(fields)
                } else {
                    carc_ir::PackedView::Union(fields)
                };
                return Ok(types.intern(carc_ir::Type::Bits {
                    width: w as u32,
                    signed,
                    four_state,
                    view: Some(view),
                }));
            }
        }
        return Ok(types.bits(w as u32, signed, four_state));
    }
    if t.is_unpacked_array() {
        if t.is_queue() || t.is_dynamically_sized_array() || t.is_associative_array() {
            let Some(el) = t.element_type() else {
                return Err("container without element type".into());
            };
            let elem = lower_type(types, &el, four, cl)?;
            if t.is_queue() {
                let b = t.queue_max_bound();
                return Ok(types.intern(carc_ir::Type::Queue {
                    elem,
                    bound: (b != 0).then_some(b),
                }));
            }
            if t.is_associative_array() {
                let key = match t.associative_index_type() {
                    Some(k) => Some(lower_type(types, &k, four, cl)?),
                    None => None,
                };
                return Ok(types.intern(carc_ir::Type::Assoc { elem, key }));
            }
            return Ok(types.intern(carc_ir::Type::Dynamic { elem }));
        }
        let Some(el) = t.element_type() else {
            return Err("unpacked array without element type".into());
        };
        let elem = lower_type(types, &el, four, cl)?;
        let r = t.fixed_unpacked_array_range();
        return Ok(types.unpacked(
            elem,
            Range {
                left: r.left,
                right: r.right,
            },
        ));
    }
    if t.is_unpacked_struct() || t.is_unpacked_union() {
        let mut fields = Vec::new();
        for f in t.fields() {
            let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                return Err("member without a type".into());
            };
            fields.push((
                carc_ir::Symbol::new(f.name()),
                lower_type(types, &ft, four, cl)?,
            ));
        }
        // An unpacked union of vectors shares one storage like a packed union (7.3): all members
        // start at bit 0, the widest decides the width, a narrower member leaves the upper bits.
        if t.is_unpacked_union() {
            let infos: Vec<_> = fields
                .iter()
                .map(|(_, ty)| types.bits_info(*ty))
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default();
            if !infos.is_empty() && infos.len() == fields.len() {
                let width = infos.iter().map(|i| i.width).max().unwrap_or(1);
                let four_state = infos.iter().any(|i| i.four_state);
                let view = carc_ir::PackedView::Union(
                    fields
                        .iter()
                        .map(|(name, ty)| carc_ir::PackedField {
                            name: name.clone(),
                            ty: *ty,
                            lsb: 0,
                        })
                        .collect(),
                );
                return Ok(types.intern(carc_ir::Type::Bits {
                    width,
                    signed: false,
                    four_state,
                    view: Some(view),
                }));
            }
        }
        // A union with a member that is not a vector (a real, a struct, an array of vectors) is
        // one bit vector too: the members read and write its low bits as their bit stream
        // (`tagged.rs`).
        if t.is_unpacked_union() {
            let members: Vec<(TypeId, u32)> = fields
                .iter()
                .zip(t.fields())
                .map(|((_, ty), f)| {
                    let w = f
                        .declared_type()
                        .or_else(|| f.value_type())
                        .map_or(0, |st| crate::tagged::member_width(types, &st, *ty));
                    (*ty, w)
                })
                .collect();
            if let Some((_, _, ty)) = crate::tagged::layout(types, &members, false) {
                return Ok(ty);
            }
        }
        return Ok(types.intern(if t.is_unpacked_struct() {
            carc_ir::Type::Struct { fields }
        } else {
            carc_ir::Type::Union { fields }
        }));
    }
    Err(format!("type '{}'", t.to_sv_string()))
}

/// `c` with its unknown bits replaced for a two-state type: X and Z become 0, or 1 with
/// `--x-assign 1` (`V3Unknown.cpp:330-355`, the `opBitsOne` / `opOr(numb1, numbx)` branches).
pub(crate) fn resolve_unknown(c: &mut ConstBits, ones: bool) {
    for (v, u) in c.value.iter_mut().zip(c.unknown.iter_mut()) {
        if ones {
            *v |= *u;
        } else {
            *v &= !*u;
        }
        *u = 0;
    }
}

/// A zero value of `ty` (used after an error so lowering can go on).
pub(crate) fn zero_const(types: &TypeTable, ty: TypeId) -> Const {
    use carc_ir::Type as T;
    match types.get(ty) {
        T::Bits { width, .. } => Const::Bits(ConstBits::zero(*width)),
        T::Real(_) => Const::Real(0.0),
        T::String => Const::Str(String::new()),
        T::Class(_) | T::Null | T::Chandle => Const::Null,
        _ => Const::Bits(ConstBits::zero(1)),
    }
}

/// An SVInt as `ConstBits` (value plane, unknown plane: `x = (0,1)`, `z = (1,1)`).
pub(crate) fn svint_bits(sv: &SVInt) -> ConstBits {
    let w = sv.bit_width();
    let mut c = ConstBits::zero(w);
    c.signed = sv.is_signed();
    if !sv.has_unknown()
        && w <= 64
        && let Some(v) = sv.as_u64()
    {
        c.value[0] = v;
        c.normalize();
        return c;
    }
    for (i, b) in sv.bits().iter().enumerate() {
        let (v, u) = match b {
            sv_lang::Bit::Zero => (false, false),
            sv_lang::Bit::One => (true, false),
            sv_lang::Bit::X => (false, true),
            sv_lang::Bit::Z => (true, true),
        };
        if v {
            c.value[i / 64] |= 1u64 << (i % 64);
        }
        if u {
            c.unknown[i / 64] |= 1u64 << (i % 64);
        }
    }
    c
}

/// A slang constant as a CIR constant of the (already lowered) slang type `t`, or `None` when the
/// shapes disagree (the caller then lowers the expression instead).
pub(crate) fn const_of(cv: &ConstantValue, t: &Type<'_>) -> Option<Const> {
    let t = t.canonical();
    if t.is_floating() {
        return cv.as_f64().map(Const::Real);
    }
    if t.is_string() {
        return cv.as_str().map(|s| Const::Str(s.to_string()));
    }
    if t.is_integral() {
        let sv = cv.as_integer()?;
        if u64::from(sv.bit_width()) != t.bit_width() {
            return None;
        }
        let mut c = svint_bits(sv);
        c.signed = t.is_signed();
        return Some(Const::Bits(c));
    }
    if t.is_unpacked_array() {
        let et = t.element_type()?;
        let elems = cv.as_array()?;
        let items: Option<Vec<Const>> = elems.iter().map(|e| const_of(e, &et)).collect();
        return items.map(Const::Aggregate);
    }
    None
}

/// Merge the types a worker added to its copy of the table (ids `>= seed`) into `main`; returns
/// the remap for those ids (`map[id - seed]`).
pub(crate) fn merge_types(main: &mut TypeTable, worker: &TypeTable, seed: usize) -> Vec<TypeId> {
    use carc_ir::{Idx, Type as T};
    let mut map: Vec<TypeId> = Vec::new();
    let fix = |t: TypeId, map: &[TypeId]| -> TypeId {
        if t.index() < seed {
            t
        } else {
            map[t.index() - seed]
        }
    };
    for (id, ty) in worker.iter_enumerated() {
        if id.index() < seed {
            continue;
        }
        let ty = match ty.clone() {
            T::Unpacked { elem, range } => T::Unpacked {
                elem: fix(elem, &map),
                range,
            },
            T::Dynamic { elem } => T::Dynamic {
                elem: fix(elem, &map),
            },
            T::Queue { elem, bound } => T::Queue {
                elem: fix(elem, &map),
                bound,
            },
            T::Assoc { elem, key } => T::Assoc {
                elem: fix(elem, &map),
                key: key.map(|k| fix(k, &map)),
            },
            T::Struct { fields } => T::Struct {
                fields: fields.into_iter().map(|(n, t)| (n, fix(t, &map))).collect(),
            },
            T::Union { fields } => T::Union {
                fields: fields.into_iter().map(|(n, t)| (n, fix(t, &map))).collect(),
            },
            other => other,
        };
        map.push(main.intern(ty));
    }
    map
}
