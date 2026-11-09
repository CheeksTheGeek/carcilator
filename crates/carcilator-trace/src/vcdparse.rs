// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A small four-state VCD reader for tests (IEEE 1800-2023 21.7.2): parse a dump file into its
//! declarations and ordered simulation commands, check the format rules, and print a canonical
//! text that is independent of the tool-defined parts (identifier codes, `$date`, `$version`)
//! so two writers can be compared by content.

use std::collections::HashMap;

/// One `$var`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Var {
    pub ty: String,
    pub width: u32,
    pub id: String,
    /// The reference text: `name`, `name [msb:lsb]` or `name[idx]`, tokens joined by a space.
    pub reference: String,
    /// Dotted scope path of the declaration (`top.u1`).
    pub scope: String,
    /// `(type, name)` of every enclosing scope.
    pub scopes: Vec<(String, String)>,
}

impl Var {
    /// `top.u1.name`: scope path and the reference without its range.
    pub fn path(&self) -> String {
        let name = self.reference.split([' ', '[']).next().unwrap_or("");
        format!("{}.{}", self.scope, name)
    }
}

/// A value change, `value` as written (`1`, `x`, `b10x`, `r1.5`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub id: String,
    pub value: String,
    /// Written as a vector (`b..`/`r..` with a space before the identifier).
    pub vector: bool,
}

/// A simulation command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    Time(u64),
    Change(Change),
    /// `$dumpvars`, `$dumpoff`, `$dumpon`, `$dumpall` with the value changes between the keyword
    /// and `$end`.
    Section(String, Vec<Change>),
    Comment(String),
}

/// A parsed file.
#[derive(Clone, Debug, Default)]
pub struct Vcd {
    pub date: Option<String>,
    pub version: Option<String>,
    pub timescale: Option<String>,
    pub vars: Vec<Var>,
    pub cmds: Vec<Cmd>,
    /// Format violations found while parsing.
    pub errors: Vec<String>,
    pub end_defs: bool,
}

fn is_value_char(c: char) -> bool {
    matches!(c, '0' | '1' | 'x' | 'X' | 'z' | 'Z')
}

/// Parse `text`. Never fails: problems land in [`Vcd::errors`].
pub fn parse(text: &str) -> Vcd {
    let mut v = Vcd::default();
    let toks: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    let mut scopes: Vec<(String, String)> = Vec::new();
    // Body of a `$keyword ... $end` command.
    let body = |i: &mut usize| -> Vec<&str> {
        let mut out = Vec::new();
        *i += 1;
        while *i < toks.len() && toks[*i] != "$end" {
            out.push(toks[*i]);
            *i += 1;
        }
        *i += 1;
        out
    };
    let mut section: Option<(String, Vec<Change>)> = None;
    while i < toks.len() {
        let t = toks[i];
        if !v.end_defs {
            match t {
                "$date" => v.date = Some(body(&mut i).join(" ")),
                "$version" => v.version = Some(body(&mut i).join(" ")),
                "$timescale" => v.timescale = Some(body(&mut i).join(" ")),
                "$comment" => {
                    let _ = body(&mut i);
                }
                "$scope" => {
                    let b = body(&mut i);
                    if b.len() == 2 {
                        scopes.push((b[0].to_string(), b[1].to_string()));
                    } else {
                        v.errors.push(format!("malformed $scope: {b:?}"));
                    }
                }
                "$upscope" => {
                    let _ = body(&mut i);
                    if scopes.pop().is_none() {
                        v.errors.push("$upscope with no open scope".into());
                    }
                }
                "$var" => {
                    let b = body(&mut i);
                    if b.len() < 4 {
                        v.errors.push(format!("malformed $var: {b:?}"));
                        continue;
                    }
                    let width = b[1].parse().unwrap_or_else(|_| {
                        v.errors.push(format!("bad $var size {}", b[1]));
                        0
                    });
                    v.vars.push(Var {
                        ty: b[0].to_string(),
                        width,
                        id: b[2].to_string(),
                        reference: b[3..].join(" "),
                        scope: scopes
                            .iter()
                            .map(|s| s.1.as_str())
                            .collect::<Vec<_>>()
                            .join("."),
                        scopes: scopes.clone(),
                    });
                }
                "$enddefinitions" => {
                    let _ = body(&mut i);
                    v.end_defs = true;
                    if !scopes.is_empty() {
                        v.errors.push("unbalanced $scope at $enddefinitions".into());
                    }
                }
                _ => {
                    v.errors
                        .push(format!("unexpected token in definitions: {t}"));
                    i += 1;
                }
            }
            continue;
        }
        // Simulation commands.
        let push = |c: Cmd, section: &mut Option<(String, Vec<Change>)>, v: &mut Vcd| match (
            section.as_mut(),
            c,
        ) {
            (Some((_, list)), Cmd::Change(ch)) => list.push(ch),
            (_, c) => v.cmds.push(c),
        };
        match t {
            "$dumpvars" | "$dumpoff" | "$dumpon" | "$dumpall" => {
                if section.is_some() {
                    v.errors.push(format!("{t} inside another section"));
                }
                section = Some((t.to_string(), Vec::new()));
                i += 1;
            }
            "$end" => {
                match section.take() {
                    Some((k, list)) => v.cmds.push(Cmd::Section(k, list)),
                    None => v.errors.push("stray $end".into()),
                }
                i += 1;
            }
            "$comment" => {
                let b = body(&mut i);
                v.cmds.push(Cmd::Comment(b.join(" ")));
            }
            _ if t.starts_with('#') => match t[1..].parse::<u64>() {
                Ok(n) => {
                    v.cmds.push(Cmd::Time(n));
                    i += 1;
                }
                Err(_) => {
                    v.errors.push(format!("bad time {t}"));
                    i += 1;
                }
            },
            _ if t.starts_with(['b', 'B', 'r', 'R']) => {
                let Some(id) = toks.get(i + 1) else {
                    v.errors
                        .push(format!("vector change {t} has no identifier"));
                    break;
                };
                let c = Change {
                    id: (*id).to_string(),
                    value: t.to_string(),
                    vector: true,
                };
                push(Cmd::Change(c), &mut section, &mut v);
                i += 2;
            }
            _ if t.chars().next().is_some_and(is_value_char) && t.len() >= 2 => {
                let c = Change {
                    id: t[1..].to_string(),
                    value: t[..1].to_string(),
                    vector: false,
                };
                push(Cmd::Change(c), &mut section, &mut v);
                i += 1;
            }
            _ => {
                v.errors.push(format!("unexpected token {t}"));
                i += 1;
            }
        }
    }
    if section.is_some() {
        v.errors.push("section without $end".into());
    }
    v
}

impl Vcd {
    /// Check the rules of 21.7.2 that can be judged from the file alone; returns the violations.
    pub fn validate(&self) -> Vec<String> {
        let mut errs = self.errors.clone();
        if !self.end_defs {
            errs.push("no $enddefinitions".into());
        }
        if self.timescale.is_none() {
            errs.push("no $timescale".into());
        }
        let ids: HashMap<&str, &Var> = self.vars.iter().map(|v| (v.id.as_str(), v)).collect();
        for v in &self.vars {
            if !v.id.bytes().all(|b| (b'!'..=b'~').contains(&b)) {
                errs.push(format!("identifier code {:?} is not printable ASCII", v.id));
            }
        }
        let mut last: Option<u64> = None;
        let check = |c: &Change, errs: &mut Vec<String>| {
            let Some(var) = ids.get(c.id.as_str()) else {
                errs.push(format!("change of undeclared code {}", c.id));
                return;
            };
            let is_vec = var.width > 1 || var.reference.contains('[') && c.vector;
            match (var.ty.as_str(), c.value.chars().next()) {
                ("real" | "realtime", Some('r' | 'R')) => {}
                ("real" | "realtime", _) => errs.push(format!("{}: real not r-formatted", var.id)),
                (_, Some('r' | 'R')) => errs.push(format!("{}: r change for non-real", var.id)),
                ("event", _) => {}
                (_, Some('b' | 'B')) => {
                    let digits = &c.value[1..];
                    if digits.is_empty()
                        || !digits.chars().all(|ch| "01xXzZ".contains(ch))
                        || digits.len() as u32 > var.width.max(1)
                    {
                        errs.push(format!("{}: bad vector digits {}", var.id, c.value));
                    }
                    let lower = digits.to_ascii_lowercase();
                    if crate::lrm::shorten(&lower) != lower {
                        errs.push(format!(
                            "{}: vector {} not in shortest form",
                            var.id, c.value
                        ));
                    }
                }
                _ => {
                    if var.width != 1 {
                        errs.push(format!(
                            "{}: scalar change of a {}-bit var",
                            var.id, var.width
                        ));
                    }
                }
            }
            let _ = is_vec;
        };
        for c in &self.cmds {
            match c {
                Cmd::Time(t) => {
                    if last.is_some_and(|l| *t <= l) {
                        errs.push(format!("time #{t} does not increase (last {last:?})"));
                    }
                    last = Some(*t);
                }
                Cmd::Change(ch) => {
                    if last.is_none() {
                        errs.push("value change before any #time".into());
                    }
                    check(ch, &mut errs);
                }
                Cmd::Section(_, list) => list.iter().for_each(|ch| check(ch, &mut errs)),
                Cmd::Comment(_) => {}
            }
        }
        errs
    }

    /// Canonical text: declarations by path, then the commands with identifier codes replaced
    /// by variable paths and vector values left-extended-normalised, one item per line.
    pub fn canonical(&self) -> String {
        let mut s = String::new();
        if let Some(t) = &self.timescale {
            s.push_str(&format!("timescale {t}\n"));
        }
        for v in &self.vars {
            s.push_str(&format!(
                "var {} {} {} {}\n",
                v.ty,
                v.width,
                v.path(),
                v.reference
            ));
        }
        let name = |id: &str| -> String {
            self.vars
                .iter()
                .find(|v| v.id == id)
                .map_or_else(|| format!("?{id}"), Var::path)
        };
        let fmt = |c: &Change| -> String {
            let val = if c.vector && c.value.starts_with(['b', 'B']) {
                format!("b{}", c.value[1..].to_ascii_lowercase())
            } else {
                c.value.to_ascii_lowercase()
            };
            format!("{}={}", name(&c.id), val)
        };
        for c in &self.cmds {
            match c {
                Cmd::Time(t) => s.push_str(&format!("#{t}\n")),
                Cmd::Change(ch) => s.push_str(&format!("{}\n", fmt(ch))),
                Cmd::Section(k, list) => {
                    s.push_str(&format!("{k} {{\n"));
                    for ch in list {
                        s.push_str(&format!("  {}\n", fmt(ch)));
                    }
                    s.push_str("}\n");
                }
                Cmd::Comment(_) => {}
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LRM_EXAMPLE: &str = "$date June 26, 1989 10:05:41 $end
$version VERILOG-SIMULATOR 1.0a $end
$timescale 1 ns $end
$scope module top $end
$scope module m1 $end
$var trireg 1 *@ net1 $end
$var reg 32 (k accumulator[31:0] $end
$upscope $end
$upscope $end
$enddefinitions $end
#500
$dumpvars
x*@
bx (k
$end
#505
0*@
b10zx1110x11100 (k
#535
$dumpall 0*@ bz (k $end
#1000
$dumpoff x*@ bx (k $end
";

    #[test]
    fn parses_the_lrm_example() {
        let v = parse(LRM_EXAMPLE);
        assert!(v.validate().is_empty(), "{:?}", v.validate());
        assert_eq!(v.vars.len(), 2);
        assert_eq!(v.vars[1].path(), "top.m1.accumulator");
        assert_eq!(v.timescale.as_deref(), Some("1 ns"));
        assert!(matches!(&v.cmds[1], Cmd::Section(k, l) if k == "$dumpvars" && l.len() == 2));
    }

    #[test]
    fn rejects_unshortened_vectors_and_time_going_back() {
        let bad = "$timescale 1 ns $end $scope module t $end $var reg 4 ! a $end $upscope $end
$enddefinitions $end #5 b0010 ! #3 b1 !";
        let errs = parse(bad).validate();
        assert!(errs.iter().any(|e| e.contains("shortest")), "{errs:?}");
        assert!(
            errs.iter().any(|e| e.contains("does not increase")),
            "{errs:?}"
        );
    }
}
