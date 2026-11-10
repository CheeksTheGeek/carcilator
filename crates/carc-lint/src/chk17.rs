// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! IEEE 1800-2023 17.2 and 17.7.1: rules on checker declarations that slang checks only for a
//! checker that is instantiated, or not at all. They are read from the syntax:
//!
//! * an input formal argument shall not be modified (17.2);
//! * in a checker `always_ff` only nonblocking assignments are allowed (17.7.1);
//! * a continuous or blocking assignment to a free (`rand`) checker variable is illegal (17.7.1);
//! * a checker variable shall not be assigned through its hierarchical name (17.7.1).

use std::collections::HashSet;
use std::sync::Arc;

use sv_lang::kinds::{SyntaxKind as SK, TokenKind};
use sv_lang::{Child, Node};

use crate::ctx::Ctx;

type Err = (String, Arc<str>, usize, usize, String);

fn first_word(s: &str) -> &str {
    let s = s.trim_start();
    let e = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
        .unwrap_or(s.len());
    &s[..e]
}

fn last_word(s: &str) -> &str {
    let s = s.trim_end();
    let b = s
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
        .map_or(0, |i| i + 1);
    &s[b..]
}

/// Input formals and `rand` variables of one checker declaration.
struct Names {
    inputs: HashSet<String>,
    free: HashSet<String>,
}

fn collect(chk: &Node<'_>) -> Names {
    let mut n = Names {
        inputs: HashSet::new(),
        free: HashSet::new(),
    };
    // Formals: the direction of an omitted one is inherited, the first is an input.
    let mut input = true;
    for d in chk.descendants() {
        match d.kind() {
            SK::AssertionItemPort => {
                let t = d.text();
                let t = t.trim();
                match first_word(t) {
                    "input" => input = true,
                    "output" => input = false,
                    _ => {}
                }
                let decl = t.split('=').next().unwrap_or(t);
                if input {
                    n.inputs.insert(last_word(decl).to_string());
                }
            }
            SK::CheckerDataDeclaration => {
                let t = d.text();
                let t = t.trim();
                if first_word(t) == "rand" {
                    // `rand [const] type a = 0, b;`: the declarator names.
                    let body = t.trim_end_matches(';');
                    for part in body.split(',') {
                        // The declarator name: before `=`, without unpacked dimensions.
                        let mut decl = part.split('=').next().unwrap_or(part).trim_end();
                        while decl.ends_with(']') {
                            decl = decl.rsplit_once('[').map_or("", |x| x.0).trim_end();
                        }
                        let w = last_word(decl);
                        if !w.is_empty() {
                            n.free.insert(w.to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    n
}

fn lhs_name(assign: &Node<'_>) -> Option<String> {
    let l = assign.children().next()?;
    (l.kind() == SK::IdentifierName).then(|| l.text().trim().to_string())
}

fn check_checker(chk: &Node<'_>, file: &str, text: &Arc<str>, out: &mut Vec<Err>) {
    let names = collect(chk);
    let mut err = |n: &Node<'_>, msg: &str| {
        let r = n.byte_range();
        out.push((
            file.to_string(),
            text.clone(),
            r.start,
            r.len(),
            msg.to_string(),
        ));
    };
    for d in chk.descendants() {
        match d.kind() {
            SK::ContinuousAssign => {
                for a in d.descendants() {
                    if a.kind() == SK::AssignmentExpression
                        && let Some(n) = lhs_name(&a)
                        && names.free.contains(&n)
                    {
                        err(
                            &a,
                            &format!(
                                "continuous assignment to the free checker variable '{n}' is illegal (IEEE 1800-2023 17.7.1)"
                            ),
                        );
                    }
                }
            }
            SK::AlwaysFFBlock | SK::AlwaysCombBlock | SK::AlwaysLatchBlock => {
                let ff = d.kind() == SK::AlwaysFFBlock;
                for a in d.descendants() {
                    match a.kind() {
                        SK::AssignmentExpression => {
                            if ff {
                                err(
                                    &a,
                                    "only nonblocking assignments are allowed in a checker always_ff (IEEE 1800-2023 17.7.1)",
                                );
                            }
                            if let Some(n) = lhs_name(&a) {
                                if names.free.contains(&n) {
                                    err(
                                        &a,
                                        &format!(
                                            "blocking assignment to the free checker variable '{n}' is illegal (IEEE 1800-2023 17.7.1)"
                                        ),
                                    );
                                }
                                if names.inputs.contains(&n) {
                                    err(
                                        &a,
                                        &format!(
                                            "the input checker formal argument '{n}' shall not be modified (IEEE 1800-2023 17.2)"
                                        ),
                                    );
                                }
                            }
                        }
                        SK::NonblockingAssignmentExpression => {
                            if let Some(n) = lhs_name(&a)
                                && names.inputs.contains(&n)
                            {
                                err(
                                    &a,
                                    &format!(
                                        "the input checker formal argument '{n}' shall not be modified (IEEE 1800-2023 17.2)"
                                    ),
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn run(cx: &mut Ctx<'_>) {
    let mut errs: Vec<Err> = Vec::new();
    let trees = cx.trees();
    // Quick exit: no checker anywhere.
    if !trees.iter().any(|(_, _, t)| t.contains("checker")) {
        return;
    }
    let mut checker_names: HashSet<String> = HashSet::new();
    for (t, _, _) in trees {
        for d in t.root().descendants() {
            if d.kind() == SK::CheckerDeclaration {
                for c in d.children_with_tokens() {
                    if let Child::Token(tok) = c
                        && tok.kind() == TokenKind::Identifier
                    {
                        checker_names.insert(tok.text().to_string());
                        break;
                    }
                }
            }
        }
    }
    for (t, file, text) in trees {
        let Some(file) = file else { continue };
        for d in t.root().descendants() {
            match d.kind() {
                SK::CheckerDeclaration => check_checker(&d, file, text, &mut errs),
                SK::HierarchyInstantiation | SK::CheckerInstantiation => {}
                _ => {}
            }
        }
        // `inst.var = ...` where `inst` is a checker instance of the same scope.
        let mut insts: HashSet<String> = HashSet::new();
        for d in t.root().descendants() {
            if d.kind() == SK::HierarchyInstantiation {
                let txt = d.text();
                if checker_names.contains(first_word(&txt)) {
                    let rest = txt.trim_start()[first_word(&txt).len()..].to_string();
                    for part in rest.split("),") {
                        let nm = part.split('(').next().unwrap_or("");
                        let w = last_word(nm);
                        if !w.is_empty() {
                            insts.insert(w.to_string());
                        }
                    }
                }
            }
        }
        if insts.is_empty() {
            continue;
        }
        for d in t.root().descendants() {
            if matches!(
                d.kind(),
                SK::AssignmentExpression | SK::NonblockingAssignmentExpression
            ) && let Some(l) = d.children().next()
                && l.kind() != SK::IdentifierName
            {
                let lt = l.text();
                if let Some((head, _)) = lt.trim().split_once('.')
                    && insts.contains(head.trim())
                {
                    let r = d.byte_range();
                    errs.push((
                        file.clone(),
                        text.clone(),
                        r.start,
                        r.len(),
                        "a checker variable shall not be assigned through its hierarchical name (IEEE 1800-2023 17.7.1)".to_string(),
                    ));
                }
            }
        }
    }
    for (f, t, off, len, msg) in errs {
        cx.error_at(&f, &t, off, len, &msg);
    }
}
