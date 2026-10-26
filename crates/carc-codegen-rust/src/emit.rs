// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Workspace and source emission.

use crate::native;
use crate::{GenOptions, GenReport};
use carc_ir::{BlockId, Body, Design, Idx, Op, Terminator, ValueId};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io;
use std::path::Path;

/// FNV-1a: a stable hash that does not change between runs or toolchains.
fn fnv(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// One body to compile.
struct Unit<'a> {
    owner: &'static str, // "Def" | "Pkg" | "Class"
    owner_ix: usize,
    body_ix: usize,
    body: &'a Body,
}

/// Write `path` only when the content differs (keeps mtimes, so cargo does not rebuild).
fn write_if_changed(path: &Path, content: &[u8], count: &mut usize) -> io::Result<()> {
    if std::fs::read(path).is_ok_and(|old| old == content) {
        return Ok(());
    }
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, content)?;
    *count += 1;
    Ok(())
}

pub fn generate(design: &Design, opts: &GenOptions, out_dir: &Path) -> io::Result<GenReport> {
    let mut report = GenReport {
        workspace: out_dir.to_path_buf(),
        binary: format!("{}_top", opts.crate_prefix),
        exe: {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            out_dir.hash(&mut h);
            format!(
                "{}_top_{:012x}",
                opts.crate_prefix,
                h.finish() & 0xffff_ffff_ffff
            )
        },
        ..GenReport::default()
    };
    // Owners with their group-assignment keys.
    let mut owners: Vec<(String, Vec<Unit>)> = Vec::new();
    for (i, def) in design.defs.iter().enumerate() {
        let units = def
            .bodies
            .iter()
            .enumerate()
            .map(|(b, body)| Unit {
                owner: "Def",
                owner_ix: i,
                body_ix: b,
                body,
            })
            .collect();
        owners.push((format!("def:{}", def.name.as_str()), units));
    }
    for (i, p) in design.packages.iter().enumerate() {
        let units = p
            .bodies
            .iter()
            .enumerate()
            .map(|(b, body)| Unit {
                owner: "Pkg",
                owner_ix: i,
                body_ix: b,
                body,
            })
            .collect();
        owners.push((format!("pkg:{}", p.name.as_str()), units));
    }
    for (i, c) in design.classes.iter().enumerate() {
        let units = c
            .bodies
            .iter()
            .enumerate()
            .map(|(b, body)| Unit {
                owner: "Class",
                owner_ix: i,
                body_ix: b,
                body,
            })
            .collect();
        owners.push((format!("class:{}", c.name.as_str()), units));
    }
    let ngroups = owners.len().div_ceil(opts.defs_per_group.max(1)).max(1);
    let mut groups: Vec<Vec<Unit>> = (0..ngroups).map(|_| Vec::new()).collect();
    for (key, units) in owners {
        groups[(fnv(&key) % ngroups as u64) as usize].extend(units);
    }

    let root = out_dir.join("c");
    let rt = opts.crates_root.join("carc-codegen-rt");
    let mut files = 0usize;
    write_if_changed(
        &out_dir.join("Cargo.toml"),
        WORKSPACE_TOML.as_bytes(),
        &mut files,
    )?;
    if let Ok(lock) = std::fs::read(opts.crates_root.join("../Cargo.lock"))
        && !out_dir.join("Cargo.lock").exists()
    {
        std::fs::write(out_dir.join("Cargo.lock"), lock)?;
    }

    for (k, units) in groups.iter().enumerate() {
        let name = format!("{}_g{k}", opts.crate_prefix);
        let dir = root.join(&name);
        let toml = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\n\n[dependencies]\ncarc-codegen-rt = {{ path = {:?} }}\n",
            rt.display().to_string()
        );
        write_if_changed(&dir.join("Cargo.toml"), toml.as_bytes(), &mut files)?;
        let src = group_source(design, units, opts, &mut report);
        write_if_changed(&dir.join("src/lib.rs"), src.as_bytes(), &mut files)?;
        report.groups.push(name);
    }

    // Top crate.
    let top = root.join(&report.binary);
    let mut toml = format!(
        "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[[bin]]\nname = \"{}\"\npath = \"src/main.rs\"\n\n[dependencies]\ncarc-codegen-rt = {{ path = {:?} }}\n",
        report.binary,
        report.exe,
        rt.display().to_string()
    );
    for g in &report.groups {
        let _ = writeln!(toml, "{g} = {{ path = \"../{g}\" }}");
    }
    write_if_changed(&top.join("Cargo.toml"), toml.as_bytes(), &mut files)?;
    let blob = carc_codegen_rt::encode(design).map_err(io::Error::other)?;
    write_if_changed(&top.join("design.bin"), &blob, &mut files)?;
    let mut main = String::from(
        "// Generated by carc-codegen-rust. Do not edit.\nstatic DESIGN: &[u8] = include_bytes!(\"../design.bin\");\n\nfn main() {\n    std::process::exit(carc_codegen_rt::run(\n        DESIGN,\n        &[\n",
    );
    for g in &report.groups {
        let _ = writeln!(main, "            {g}::CODE,");
    }
    main.push_str("        ],\n    ));\n}\n");
    write_if_changed(&top.join("src/main.rs"), main.as_bytes(), &mut files)?;
    report.files_written = files;
    Ok(report)
}

const WORKSPACE_TOML: &str = "[workspace]\nresolver = \"3\"\nmembers = [\"c/*\"]\n\n[profile.release]\nopt-level = 2\ncodegen-units = 16\nlto = false\ndebug = false\nincremental = false\n";

/// Source of one group crate.
fn group_source(
    design: &Design,
    units: &[Unit],
    opts: &GenOptions,
    report: &mut GenReport,
) -> String {
    let mut s = String::from(
        "// Generated by carc-codegen-rust. Do not edit.\n#![allow(unused, clippy::all)]\nuse carc_codegen_rt::{BodyOwner, CodeBody, CodeEntry, Exec, SegExit, SegFn, nat};\n\ntype R = Result<SegExit, String>;\n\n",
    );
    let mut entries = String::new();
    for u in units {
        let tag = format!("{}{}_{}", u.owner.to_lowercase(), u.owner_ix, u.body_ix);
        let plan = Plan::new(design, u.body, opts.max_ops_per_fn);
        let mut block_tables = Vec::new();
        for (bi, segs) in plan.segs.iter().enumerate() {
            let mut table = Vec::new();
            for (si, seg) in segs.iter().enumerate() {
                let fname = format!("s_{tag}_b{bi}_{si}");
                plan.emit_segment(&mut s, &fname, bi, si, report);
                table.push(format!("({}, {fname} as SegFn)", seg.start));
                report.functions += 1;
            }
            block_tables.push(format!("&[{}]", table.join(", ")));
        }
        let _ = write!(
            s,
            "static CB_{tag}: CodeBody = CodeBody {{ blocks: &[{}] }};\n\n",
            block_tables.join(", ")
        );
        let _ = writeln!(
            entries,
            "    (BodyOwner::{}({}), {}, &CB_{tag}),",
            u.owner, u.owner_ix, u.body_ix
        );
    }
    let _ = write!(s, "pub static CODE: &[CodeEntry] = &[\n{entries}];\n");
    s
}

/// A run of ops `[start, end)` of one block compiled into one function.
struct Seg {
    start: usize,
    end: usize,
    /// The last op pushes a frame (call, `new`): the function returns right after it.
    pushes: bool,
}

/// How one body is compiled: segmentation, which ops are native, which native values must also
/// be stored in the frame (because something outside their segment reads them).
struct Plan<'a> {
    d: &'a Design,
    body: &'a Body,
    segs: Vec<Vec<Seg>>,
    native: HashSet<ValueId>,
    /// Native values read by anything other than a native op or native branch of the same segment.
    stored: HashSet<ValueId>,
    /// Blocks whose `Branch` terminator is compiled natively.
    native_branch: HashSet<usize>,
}

impl<'a> Plan<'a> {
    fn new(d: &'a Design, body: &'a Body, cap: usize) -> Self {
        let mut native = HashSet::new();
        let mut segs: Vec<Vec<Seg>> = Vec::new();
        for blk in body.blocks.iter() {
            for &v in &blk.ops {
                if native::is_native(d, body, v) {
                    native.insert(v);
                }
            }
            segs.push(split_segments(&blk.ops, body, cap));
        }
        // Segment of each op.
        let mut seg_of: HashMap<ValueId, (usize, usize)> = HashMap::new();
        for (bi, blk) in body.blocks.iter().enumerate() {
            for (si, sg) in segs[bi].iter().enumerate() {
                for &v in &blk.ops[sg.start..sg.end] {
                    seg_of.insert(v, (bi, si));
                }
            }
        }
        let mut native_branch = HashSet::new();
        let mut stored = HashSet::new();
        for (bi, blk) in body.blocks.iter().enumerate() {
            // A native branch lives in the block's last segment (a block with no ops gets one).
            if let Terminator::Branch { cond, .. } = &blk.term
                && native::nty(d, body, *cond).is_some()
                && !segs[bi].last().is_some_and(|s| s.pushes)
            {
                native_branch.insert(bi);
            }
        }
        for (bi, blk) in body.blocks.iter().enumerate() {
            for &u in &blk.ops {
                let here = seg_of[&u];
                body.values[u].op.operands(&mut |v| {
                    if native.contains(&v)
                        && !(native.contains(&u) && seg_of.get(&v) == Some(&here))
                    {
                        stored.insert(v);
                    }
                });
            }
            let last = (bi, segs[bi].len().wrapping_sub(1));
            blk.term.operands(&mut |v| {
                let local = native_branch.contains(&bi)
                    && matches!(&blk.term, Terminator::Branch { cond, .. } if *cond == v)
                    && seg_of.get(&v) == Some(&last);
                if native.contains(&v) && !local {
                    stored.insert(v);
                }
            });
        }
        // Native branches need a segment even in blocks without ops.
        for bi in &native_branch {
            if segs[*bi].is_empty() {
                segs[*bi].push(Seg {
                    start: 0,
                    end: 0,
                    pushes: false,
                });
            }
        }
        // Blocks that end in a native `Jump` and have no ops need one too.
        for (bi, blk) in body.blocks.iter().enumerate() {
            if segs[bi].is_empty() && matches!(blk.term, Terminator::Jump(_)) {
                segs[bi].push(Seg {
                    start: 0,
                    end: 0,
                    pushes: false,
                });
            }
        }
        Plan {
            d,
            body,
            segs,
            native,
            stored,
            native_branch,
        }
    }

    fn emit_segment(
        &self,
        s: &mut String,
        name: &str,
        bi: usize,
        si: usize,
        report: &mut GenReport,
    ) {
        let blk = &self.body.blocks[BlockId::new(bi)];
        let seg = &self.segs[bi][si];
        let last = si + 1 == self.segs[bi].len();
        let _ = writeln!(s, "fn {name}(x: &mut Exec<'_, '_>) -> R {{");
        let mut have: HashSet<ValueId> = HashSet::new();
        for (k, &v) in blk.ops[seg.start..seg.end].iter().enumerate() {
            let pc = seg.start + k;
            if self.native.contains(&v) {
                let e = native::expr(self.d, self.body, v).expect("native op has an expression");
                self.body.values[v].op.operands(&mut |o| {
                    if have.insert(o) {
                        let _ = writeln!(
                            s,
                            "    let {} = x.get_u64({})?;",
                            native::name(o),
                            o.index()
                        );
                    }
                });
                let _ = writeln!(s, "    let {} = {e};", native::name(v));
                have.insert(v);
                if self.stored.contains(&v) {
                    let w = self
                        .d
                        .types
                        .bits_info(self.body.values[v].ty)
                        .map_or(1, |i| i.width);
                    let _ = writeln!(s, "    x.set_u64({}, {w}, {});", v.index(), native::name(v));
                }
                report.native_ops += 1;
            } else if seg.pushes && pc + 1 == seg.end {
                let _ = writeln!(s, "    x.op({pc})?;\n    return Ok(SegExit::Next);");
                report.delegated_ops += 1;
            } else {
                let _ = writeln!(s, "    x.op({pc})?;");
                report.delegated_ops += 1;
            }
        }
        if seg.pushes {
            s.push_str("}\n\n");
            return;
        }
        if !last {
            let _ = writeln!(s, "    x.set_pc({});\n    Ok(SegExit::Next)", seg.end);
        } else {
            match &blk.term {
                Terminator::Jump(t) => {
                    let _ = writeln!(s, "    x.end_ops();\n    Ok(x.goto({}))", t.index());
                }
                Terminator::Branch {
                    cond, then_, else_, ..
                } if self.native_branch.contains(&bi) => {
                    if !have.contains(cond) {
                        let _ = writeln!(
                            s,
                            "    let {} = x.get_u64({})?;",
                            native::name(*cond),
                            cond.index()
                        );
                    }
                    let _ = writeln!(
                        s,
                        "    x.end_ops();\n    Ok(x.goto(if {} != 0 {{ {} }} else {{ {} }}))",
                        native::name(*cond),
                        then_.index(),
                        else_.index()
                    );
                }
                _ => {
                    let _ = writeln!(s, "    x.end_ops();\n    Ok(SegExit::Next)");
                }
            }
        }
        s.push_str("}\n\n");
    }
}

/// Ranges covering `ops` in order, split after frame-pushing ops and at `cap` ops.
fn split_segments(ops: &[ValueId], body: &Body, cap: usize) -> Vec<Seg> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, &v) in ops.iter().enumerate() {
        let pushes = matches!(body.values[v].op, Op::Call { .. } | Op::New { .. });
        if pushes || i + 1 - start >= cap {
            out.push(Seg {
                start,
                end: i + 1,
                pushes,
            });
            start = i + 1;
        }
    }
    if start < ops.len() {
        out.push(Seg {
            start,
            end: ops.len(),
            pushes: false,
        });
    }
    out
}
