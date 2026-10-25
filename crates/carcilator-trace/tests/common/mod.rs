//! Replays a scenario file (the format `tools/trace-golden/driver.cpp` reads) through the
//! Rust [`Tracer`], so a backend can be compared with the C++ oracle's golden output.
#![allow(dead_code)]

use std::path::PathBuf;

use carcilator_trace::{
    Backend, EnumDecl, Form, PrefixType, SigDecl, SigDirection, SigKind, SigType, Tracer,
};

pub const SCENARIOS: &[&str] = &["basic", "dumpvars", "enum", "random"];

pub fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn scenario(name: &str) -> String {
    let p = crate_dir()
        .join("tests/scenarios")
        .join(format!("{name}.scn"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

pub fn golden(name: &str, ext: &str) -> Vec<u8> {
    let p = crate_dir()
        .join("tests/golden")
        .join(format!("{name}.{ext}"));
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn un(s: &str) -> &str {
    if s == "-" { "" } else { s }
}

fn prefix_type(s: &str) -> PrefixType {
    match s {
        "module" => PrefixType::ScopeModule,
        "interface" => PrefixType::ScopeInterface,
        "array_packed" => PrefixType::ArrayPacked,
        "array_unpacked" => PrefixType::ArrayUnpacked,
        "rootio_wrapper" => PrefixType::RootioWrapper,
        "struct_packed" => PrefixType::StructPacked,
        "struct_unpacked" => PrefixType::StructUnpacked,
        "union_packed" => PrefixType::UnionPacked,
        other => panic!("prefix type {other}"),
    }
}

fn form(s: &str) -> Form {
    match s {
        "event" => Form::Event,
        "bit" => Form::Bit,
        "bus" => Form::Bus,
        "quad" => Form::Quad,
        "wide" => Form::Wide,
        "double" => Form::Double,
        other => panic!("form {other}"),
    }
}

fn kind(s: &str) -> SigKind {
    match s {
        "parameter" => SigKind::Parameter,
        "supply0" => SigKind::Supply0,
        "supply1" => SigKind::Supply1,
        "tri" => SigKind::Tri,
        "tri0" => SigKind::Tri0,
        "tri1" => SigKind::Tri1,
        "triand" => SigKind::Triand,
        "trior" => SigKind::Trior,
        "trireg" => SigKind::Trireg,
        "wire" => SigKind::Wire,
        "var" => SigKind::Var,
        other => panic!("kind {other}"),
    }
}

fn dir(s: &str) -> SigDirection {
    match s {
        "none" => SigDirection::None,
        "input" => SigDirection::Input,
        "output" => SigDirection::Output,
        "inout" => SigDirection::Inout,
        other => panic!("direction {other}"),
    }
}

fn sig_type(s: &str) -> SigType {
    match s {
        "double" => SigType::Double,
        "integer" => SigType::Integer,
        "bit" => SigType::Bit,
        "logic" => SigType::Logic,
        "int" => SigType::Int,
        "shortint" => SigType::ShortInt,
        "longint" => SigType::LongInt,
        "byte" => SigType::Byte,
        "event" => SigType::Event,
        "time" => SigType::Time,
        other => panic!("type {other}"),
    }
}

/// Little-endian 32-bit words from a big-endian hex string.
fn hex_words(hex: &str) -> Vec<u32> {
    let mut w = Vec::new();
    let mut end = hex.len();
    while end > 0 {
        let beg = end.saturating_sub(8);
        w.push(u32::from_str_radix(&hex[beg..end], 16).expect("hex"));
        end = beg;
    }
    w
}

enum Op {
    Enum(EnumDecl),
    Push(String, PrefixType, i32, i32),
    Pop,
    Decl(SigDecl),
}

enum Step {
    Dump(u64, Vec<(char, u32, String)>),
    Flush,
    Close,
}

/// Replay `scn` into `backend`; returns the backend after `close`, plus the `codes`
/// value of the scenario and the tracer's final `next_code`.
pub fn replay<B: Backend>(scn: &str, backend: B) -> (B, u32, u32) {
    let mut tracer = Tracer::new(backend);
    let mut codes = 0u32;
    let mut ops = Vec::new();
    let mut steps: Vec<Step> = Vec::new();
    for raw in scn.lines() {
        let line = raw.split('#').next().unwrap_or("");
        let t: Vec<&str> = line.split_whitespace().collect();
        let Some(&cmd) = t.first() else { continue };
        match cmd {
            "timeunit" => tracer.set_time_unit(t[1]),
            "timeres" => tracer.set_time_resolution(t[1]),
            "dumpvars" => tracer.dumpvars(t[1].parse().expect("level"), un(t[2])),
            "codes" => codes = t[1].parse().expect("codes"),
            "enum" => {
                let n: usize = t[4].parse().expect("n");
                let items = (0..n)
                    .map(|i| (t[5 + 2 * i].to_string(), t[6 + 2 * i].to_string()))
                    .collect();
                ops.push(Op::Enum(EnumDecl {
                    dtype_enum: t[1].parse().expect("dtype"),
                    name: un(t[2]).to_string(),
                    min_val_bits: t[3].parse().expect("minValbits"),
                    items,
                }));
            }
            "push" => ops.push(Op::Push(
                un(t[1]).to_string(),
                prefix_type(t[2]),
                t[3].parse().expect("left"),
                t[4].parse().expect("right"),
            )),
            "pop" => ops.push(Op::Pop),
            "decl" => {
                let mut d = SigDecl::new(
                    t[1].parse().expect("code"),
                    un(t[2]),
                    form(t[3]),
                    t[4].parse().expect("msb"),
                    t[5].parse().expect("lsb"),
                );
                let arraynum: i32 = t[6].parse().expect("arraynum");
                d.array = (arraynum >= 0).then_some(arraynum);
                d.kind = kind(t[7]);
                d.dir = dir(t[8]);
                d.ty = sig_type(t[9]);
                d.dtype_enum = t[10].parse().expect("dtypenum");
                ops.push(Op::Decl(d));
            }
            "dump" => steps.push(Step::Dump(t[1].parse().expect("time"), Vec::new())),
            "v" | "d" | "e" => {
                let Some(Step::Dump(_, vals)) = steps.last_mut() else {
                    panic!("value before dump")
                };
                vals.push((
                    cmd.chars().next().expect("cmd"),
                    t[1].parse().expect("code"),
                    t.get(2).copied().unwrap_or("").to_string(),
                ));
            }
            "flush" => steps.push(Step::Flush),
            "close" => steps.push(Step::Close),
            other => panic!("unknown directive {other}"),
        }
    }

    tracer.open();
    for op in ops {
        match op {
            Op::Enum(e) => tracer.declare_enum(&e),
            Op::Push(n, ty, l, r) => tracer.push_prefix_lr(&n, ty, l, r),
            Op::Pop => tracer.pop_prefix(),
            Op::Decl(d) => {
                tracer.declare(&d);
            }
        }
    }
    tracer.end_decls();
    let next_code = tracer.next_code();

    for s in steps {
        match s {
            Step::Dump(time, vals) => {
                tracer.set_time(time);
                for (k, code, hex) in vals {
                    match k {
                        'e' => tracer.event(code),
                        'd' => {
                            let bits = u64::from_str_radix(&hex, 16).expect("hex16");
                            tracer.change_double(code, f64::from_bits(bits));
                        }
                        _ => tracer.change(code, &hex_words(&hex)),
                    }
                }
            }
            Step::Flush => tracer.flush(),
            Step::Close => tracer.close().expect("close"),
        }
    }
    // The driver always closes at the end
    tracer.close().expect("close");
    (tracer.into_backend(), codes, next_code)
}
