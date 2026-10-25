//! Port of the enums and declaration shapes of verilated_trace.h (Verilator 5.053 rev 1838b6ed0)
//!
//! Backend-neutral description of what a traced model declares: scopes (with their
//! prefix type) and signals (name, width, kind, direction, array/struct shape).
//! Nothing here knows about the AST or any code generator.

/// `VerilatedTracePrefixType` (verilated_trace.h)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefixType {
    ArrayPacked,
    ArrayUnpacked,
    RootioWrapper,
    ScopeModule,
    ScopeInterface,
    StructPacked,
    StructUnpacked,
    UnionPacked,
}

/// `VerilatedTraceSigDirection` (verilated_trace.h)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigDirection {
    None,
    Input,
    Output,
    Inout,
}

/// `VerilatedTraceSigKind` (verilated_trace.h)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigKind {
    Parameter,
    Supply0,
    Supply1,
    Tri,
    Tri0,
    Tri1,
    Triand,
    Trior,
    Trireg,
    Wire,
    Var,
}

/// `VerilatedTraceSigType` (verilated_trace.h)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigType {
    Double,
    Integer,
    Bit,
    Logic,
    Int,
    ShortInt,
    LongInt,
    Byte,
    Event,
    Time,
}

/// Which `decl*` entry point of the C++ writers a signal uses (declEvent, declBit,
/// declBus, declQuad, declWide, declDouble).  It selects how values are emitted and
/// whether the declaration carries a `[msb:lsb]` range ("bussed").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Event,
    Bit,
    /// Up to 32 bits (emitted as CData / SData / IData by width).
    Bus,
    /// 33 to 64 bits.
    Quad,
    /// More than 64 bits.
    Wide,
    Double,
}

impl Form {
    /// Whether the declaration prints a `[msb:lsb]` range (`bussed` in the C++ `declare`).
    pub fn is_bussed(self) -> bool {
        matches!(self, Form::Bus | Form::Quad | Form::Wide)
    }
}

/// One signal declaration (one `decl*` call).  Several declarations may share a `code`
/// (aliases); the code is the identity of the value storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SigDecl {
    pub code: u32,
    pub name: String,
    pub form: Form,
    pub msb: i32,
    pub lsb: i32,
    /// `Some(n)` for an unpacked-array element (the `*Array` decl variants).
    pub array: Option<i32>,
    pub kind: SigKind,
    pub dir: SigDirection,
    pub ty: SigType,
    /// Enum table number registered with `declare_enum` (0 = none).
    pub dtype_enum: i32,
}

impl SigDecl {
    /// A declaration with default kind/direction/type for the given form.
    pub fn new(code: u32, name: &str, form: Form, msb: i32, lsb: i32) -> SigDecl {
        let (msb, lsb) = match form {
            Form::Event | Form::Bit => (0, 0),
            Form::Double => (63, 0),
            _ => (msb, lsb),
        };
        SigDecl {
            code,
            name: name.to_string(),
            form,
            msb,
            lsb,
            array: None,
            kind: SigKind::Var,
            dir: SigDirection::None,
            ty: if form == Form::Double {
                SigType::Double
            } else if form == Form::Event {
                SigType::Event
            } else {
                SigType::Logic
            },
            dtype_enum: 0,
        }
    }

    /// `bits` of the C++ `declare`: `|msb - lsb| + 1`.
    pub fn bits(&self) -> u32 {
        (self.msb - self.lsb).unsigned_abs() + 1
    }

    /// Number of trace codes this signal occupies (what V3Trace reserves for it).
    pub fn code_span(&self) -> u32 {
        code_span(self.form, self.bits())
    }
}

/// Number of consecutive trace codes a value of this form and width occupies:
/// one word for up to 32 bits, two for quads and doubles, one per 32-bit word when wide.
pub fn code_span(form: Form, bits: u32) -> u32 {
    match form {
        Form::Event | Form::Bit | Form::Bus => 1,
        Form::Quad | Form::Double => 2,
        Form::Wide => bits.div_ceil(32),
    }
}

/// The part of the C++ `lastWord` helper shared by all writers (verilated_trace.h:281).
pub fn last_word(s: &str) -> &str {
    match s.rfind(' ') {
        Some(i) => &s[i + 1..],
        None => s,
    }
}
