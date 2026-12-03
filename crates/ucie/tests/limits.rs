// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The limits gate: every numeric limit of the checker (`lim*("name", value)`, the hooks of the mutation run) has a row in `docs/ref/ucie/limits.tsv` that either cites the
//! specification (`UCIe 4.0 <section / table / figure>`) or says `defined here: <why>`, the value in the table is the value in the code, and no row is stale. Every numeric model
//! constant that is not an encoding has a doc comment that cites the specification or says "defined here". A new limit or constant without its label fails this test.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn sources() -> Vec<(String, String)> {
    let mut v = Vec::new();
    for e in fs::read_dir(root().join("src")).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name.ends_with(".rs") && !matches!(name.as_str(), "msg_table.rs" | "seq_table.rs" | "rules_since.rs" | "mutation.rs") {
            v.push((name, fs::read_to_string(&p).unwrap()));
        }
    }
    v.sort();
    v
}

/// (name, literal) of every `lim("name", literal)`, `limu(..)`, `lim_ui(..)` in the sources.
fn code_limits() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for (file, text) in sources() {
        for line in text.lines() {
            let mut rest = line;
            while let Some(i) = rest.find("lim") {
                let tail = &rest[i..];
                let after = tail.trim_start_matches("limu").trim_start_matches("lim_ui").trim_start_matches("lim");
                if let Some(a) = after.strip_prefix("(\"")
                    && let Some(q) = a.find('"')
                {
                    let name = a[..q].to_string();
                    let lit: String = a[q + 1..].trim_start_matches(',').trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    out.push((file.clone(), name, lit));
                }
                rest = &rest[i + 3..];
            }
        }
    }
    out
}

fn table() -> BTreeMap<String, (String, String)> {
    let text = fs::read_to_string(root().join("../../docs/ref/ucie/limits.tsv")).expect("docs/ref/ucie/limits.tsv");
    let mut m = BTreeMap::new();
    for l in text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let f: Vec<&str> = l.splitn(3, '\t').collect();
        assert_eq!(f.len(), 3, "limits.tsv row `{l}` needs name, value, source");
        assert!(m.insert(f[0].to_string(), (f[1].to_string(), f[2].to_string())).is_none(), "duplicate row {}", f[0]);
    }
    m
}

#[test]
fn every_limit_of_the_checker_is_cited_or_defined_here() {
    let t = table();
    let code = code_limits();
    assert!(code.len() >= 20, "found only {} limits in the sources", code.len());
    let mut seen = std::collections::BTreeSet::new();
    for (file, name, lit) in &code {
        let (val, src) = t.get(name).unwrap_or_else(|| panic!("limit `{name}` ({file}) has no row in docs/ref/ucie/limits.tsv"));
        assert!(src.starts_with("UCIe 4.0 ") || src.starts_with("defined here"), "limit `{name}`: source `{src}` must cite `UCIe 4.0 <section>` or say `defined here`");
        if lit.chars().all(|c| c.is_ascii_digit()) {
            assert_eq!(val, lit, "limit `{name}`: the table says {val}, the code {lit}");
        }
        seen.insert(name.clone());
    }
    for k in t.keys().filter(|k| !k.starts_with("const:")) {
        assert!(seen.contains(k), "limits.tsv row `{k}` matches no limit in the sources");
    }
}

#[test]
fn every_numeric_model_constant_is_cited_or_defined_here() {
    let encodings = ["S_", "RDI_", "OP_", "SRC_", "DST_", "ST_", "AN_", "FT_", "PID", "ADV_", "FIN_", "LM_", "RT_", "RATE_", "L_", "P_", "J_"];
    let mut n = 0;
    let mut missing = Vec::new();
    for (file, text) in sources() {
        let lines: Vec<&str> = text.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            let t = l.trim_start();
            let t = t.strip_prefix("pub ").unwrap_or(t);
            let Some(rest) = t.strip_prefix("const ") else { continue };
            let Some((name, tail)) = rest.split_once(':') else { continue };
            let is_num = tail.trim_start().split_once('=').is_some_and(|(ty, v)| {
                matches!(ty.trim(), "u8" | "u16" | "u32" | "u64" | "usize" | "i32" | "i64") && v.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit())
            });
            if !is_num || encodings.iter().any(|p| name.starts_with(p)) || matches!(name, "RESET" | "ACTIVE" | "PMNAK" | "L1" | "L2" | "LINKRESET" | "LINKERROR" | "RETRAIN" | "DISABLED" | "DP" | "CP" | "CR" | "PATTERN") {
                continue;
            }
            let mut doc = String::new();
            let mut k = i;
            while k > 0 && lines[k - 1].trim_start().starts_with("///") {
                doc.push_str(lines[k - 1]);
                k -= 1;
            }
            let cited = doc.contains("defined here") || doc.contains("UCIe") || doc.contains("Table") || doc.contains("Figure") || doc.chars().any(|c| c.is_ascii_digit()) && doc.contains('.') && doc.contains('(');
            if !cited {
                missing.push(format!("{file}: {name}"));
            }
            n += 1;
        }
    }
    assert!(missing.is_empty(), "constants without a doc comment that cites the specification or says `defined here`: {missing:?}");
    assert!(n >= 15, "checked only {n} constants");
}
