#!/usr/bin/env python3
# SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
"""Generate src/v3_const/rules_gen.rs from the V3Const TREEOP tables.

Inputs (checked in next to this script):
  const_rules.json   one record per `match_<Kind>_<n>` function of Verilator's generated
                     V3Const__gen.cpp (257 rules): condition, comment and statement lines.
  const_visits.json  per-class `visit(AstX*)` bodies generated for the TREEOP kinds.

Usage: gen_const_rules.py <carc-ast OUT_DIR containing kind_gen.rs and visitor_gen.rs> <out.rs>
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
out_dir, out_path = sys.argv[1], sys.argv[2]
rules = json.load(open(os.path.join(HERE, "const_rules.json")))
visits = json.load(open(os.path.join(HERE, "const_visits.json")))

kind_src = open(os.path.join(out_dir, "kind_gen.rs")).read()
GROUPS = set(re.findall(r"^\s*(\w+),\s*$", kind_src[kind_src.index("pub enum Group") :], re.M))
vis_src = open(os.path.join(out_dir, "visitor_gen.rs")).read()
VISIT_FNS = {m.replace("_", ""): m for m in re.findall(r"fn visit_(\w+)\(", vis_src)}


def snake(s):
    s = s.replace("OOB", "Oob")
    return re.sub(r"(?<!^)(?=[A-Z])", "_", s).lower()


def visit_fn(cls):
    key = cls.lower()
    if key not in VISIT_FNS:
        raise SystemExit("no visitor method for " + cls)
    return "visit_" + VISIT_FNS[key]


# ----------------------------------------------------------------------------------------
# Tiny recursive-descent translator for the C++ expressions of the rule tables.
# Every parse function returns (rust_expr, type) with type in node|opt|bool|int.
# ----------------------------------------------------------------------------------------
TOK = re.compile(r"\s*(->|&&|==|>|!|\(|\)|,|[A-Za-z_]\w*|\d+)")


def tokenize(s):
    pos, out = 0, []
    s = s.strip()
    while pos < len(s):
        m = TOK.match(s, pos)
        if not m:
            raise ValueError("cannot tokenize %r at %r" % (s, s[pos:]))
        out.append(m.group(1))
        pos = m.end()
        while pos < len(s) and s[pos] == " ":
            pos += 1
    return out


class P:
    def __init__(self, toks):
        self.t, self.i = toks, 0
        self.pre = []  # hoisted statements

    def peek(self):
        return self.t[self.i] if self.i < len(self.t) else None

    def take(self, want=None):
        v = self.peek()
        if want is not None and v != want:
            raise ValueError("expected %r got %r in %r" % (want, v, self.t))
        self.i += 1
        return v

    # expr := and
    def and_(self):
        l = self.cmp_()
        while self.peek() == "&&":
            self.take()
            r = self.cmp_()
            l = ("(%s && %s)" % (l[0], r[0]), "bool")
        return l

    def cmp_(self):
        l = self.unary()
        if self.peek() in ("==", ">"):
            op = self.take()
            r = self.unary()
            return ("(%s %s %s)" % (l[0], op, r[0]), "bool")
        return l

    def unary(self):
        if self.peek() == "!":
            self.take()
            e = self.unary()
            if e[1] == "opt":
                return ("%s.is_none()" % e[0], "bool")
            return ("!%s" % e[0], "bool")
        return self.postfix()

    def postfix(self):
        e = self.primary()
        while self.peek() == "->":
            self.take()
            name = self.take()
            self.take("(")
            self.take(")")
            e = self.method(e, name)
        return e

    def method(self, e, name):
        c = e[0]
        bools = {
            "isZero": "ax::is_zero",
            "isNeqZero": "ax::is_neq_zero",
            "isOne": "ax::is_one",
            "isAllOnes": "ax::is_all_ones",
            "width1": "ax::width1",
            "isClassHandleValue": "ax::is_class_handle_value",
            "isPure": "purity::is_pure",
            "isPredictOptimizable": "purity::is_predict_optimizable",
        }
        if name in bools:
            return ("%s(ast, %s)" % (bools[name], c), "bool")
        if name == "width":
            return ("ax::width(ast, %s)" % c, "int")
        if name == "fileline":
            return ("ast.fileline(%s)" % c, "fl")
        if name == "ticksp":
            return ('ax::opt(ast, %s, "ticksp")' % c, "opt")
        if name == "unlinkFrBack":
            return ("ast.unlink_fr_back_nolink(%s)" % c, "node")
        return ('ax::req(ast, %s, "%s")' % (c, name), "node")

    def primary(self):
        t = self.take()
        if t == "(":
            e = self.and_()
            self.take(")")
            return e
        if t.isdigit():
            return (t, "int")
        if t in ("m_doNConst", "m_doV", "m_doCpp"):
            return ("self." + snake(t[2:]).replace("n_const", "n_const"), "bool")
        if t == "nodep":
            return ("nodep", "node")
        if t in ("VN_IS", "VN_AS", "VN_CAST"):
            self.take("(")
            e = self.postfix_noargs()
            self.take(",")
            k = self.take()
            self.take(")")
            if t == "VN_IS":
                if k in GROUPS:
                    return ("ast.kind(%s).is_group(Group::%s)" % (e, k), "bool")
                return ("(ast.kind(%s) == NodeKind::%s)" % (e, k), "bool")
            return (e, "node")
        # helper call
        if self.peek() == "(":
            self.take("(")
            args = []
            while self.peek() != ")":
                a = self.arg()
                args.append(a)
                if self.peek() == ",":
                    self.take()
            self.take(")")
            return self.call(t, args)
        raise ValueError("bad primary %r in %r" % (t, self.t))

    def postfix_noargs(self):
        return self.postfix()[0]

    def arg(self):
        return self.and_()

    def call(self, name, args):
        """`self.name(ast, args..)`; non-trivial node arguments are hoisted into a block."""
        fn = snake(name)
        pre, names = [], []
        for k, a in enumerate(args):
            if a[1] == "node" and not re.fullmatch(r"\w+", a[0]):
                pre.append("let a%d = %s;" % (k, a[0]))
                names.append("a%d" % k)
            else:
                names.append(a[0])
        call = "self.%s(ast%s)" % (fn, "".join(", " + n for n in names))
        if pre:
            return ("{ %s %s }" % (" ".join(pre), call), "bool")
        return (call, "bool")


def translate_cond(cond):
    p = P(tokenize(cond))
    e = p.and_()
    assert p.peek() is None, (cond, p.t[p.i :])
    return e[0]


# Statements of the `exec` part ---------------------------------------------------------
def split_stmts(lines):
    text = " ".join(lines)
    out, depth, cur = [], 0, ""
    for ch in text:
        cur += ch
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        elif ch == ";" and depth == 0:
            out.append(cur.strip()[:-1].strip())
            cur = ""
    assert not cur.strip(), cur
    return [s for s in out if s]


def parse_new(toks, i, tmp, emit):
    """Parse `new AstK(args...)` starting at toks[i]=='new'; emit lets; return (name, next)."""
    assert toks[i] == "new"
    kind = toks[i + 1][3:]
    assert toks[i + 2] == "("
    i += 3
    args = []
    fl = None
    while toks[i] != ")":
        if toks[i] == "new":
            n, i = parse_new(toks, i, tmp, emit)
            args.append(n)
        elif toks[i] == "nodep" and toks[i + 1] == "->" and toks[i + 2] == "fileline":
            fl = "fl"
            i += 5
        else:
            args.append(toks[i])
            i += 1
        if toks[i] == ",":
            i += 1
    i += 1
    name = "t%d" % tmp[0]
    tmp[0] += 1
    emit.append("let %s = self.mk.expr(ast, NodeKind::%s, fl, &[%s]);" % (name, kind, ", ".join(args)))
    return name, i


def translate_exec(lines):
    stmts = split_stmts(lines)
    out = []
    tmp = [0]
    for s in stmts:
        s = s.replace("VL_DO_DANGLING(nodep->deleteTree(), nodep)", "DELETE")
        m = re.match(r"AstNodeExpr\* (\w+) = (.*)->unlinkFrBack\(\)$", s)
        if m:
            p = P(tokenize(m.group(2)))
            e = p.postfix()
            out += p.pre
            out.append("let %s = ast.unlink_fr_back_nolink(%s);" % (m.group(1), e[0]))
            continue
        m = re.match(r"AstNodeExpr\* newp = (new .*)$", s)
        if m:
            toks = tokenize(m.group(1))
            emit = []
            if not any(o.startswith("let fl =") for o in out):
                out.insert(0, "let fl = ast.fileline(nodep);")
            name, _ = parse_new(toks, 0, tmp, emit)
            out += emit
            out.append("let newp = %s;" % name)
            continue
        if s == "nodep->replaceWith(newp)":
            out.append("ast.replace_with(nodep, newp);")
            continue
        if s == "DELETE":
            out.append("ast.delete_tree(nodep);")
            continue
        m = re.match(r"nodep->v3fatalSrc\((.*)\)$", s)
        if m:
            out.append("panic!(%s);" % m.group(1))
            continue
        m = re.match(r"(\w+)\((.*)\)$", s)
        if m and (m.group(1).startswith("replace") or m.group(1) in ("moveConcat", "swapSides")):
            p = P(tokenize(s))
            out.append(p.postfix()[0] + ";")
            continue
        raise ValueError("unhandled statement: %r" % s)
    return out


def strip_parens(e):
    while e.startswith("("):
        d = 0
        for i, ch in enumerate(e):
            d += ch == "("
            d -= ch == ")"
            if d == 0:
                break
        if i != len(e) - 1:
            break
        e = e[1:-1]
    return e


def gen_rule(r):
    name = "match_%s_%d" % (snake(r["ty"]), r["n"])
    com = r["com"].lstrip("/ ").strip()
    cond = strip_parens(translate_cond(r["cond"]))
    body = translate_exec(r["exec"])
    o = []
    o.append("    /// `%s`" % com.replace("`", "'"))
    o.append("    #[allow(clippy::nonminimal_bool, clippy::too_many_lines)]")
    o.append("    pub(super) fn %s(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {" % name)
    o.append("        if %s {" % cond)
    for b in body:
        o.append("            " + b)
    if not (body and body[-1].startswith("panic!(")):
        o.append("            return true;")
    o.append("        }")
    o.append("        false")
    o.append("    }")
    return "\n".join(o)


def gen_visit(kind, lines):
    fn = visit_fn(kind)
    o = ["    fn %s(&mut self, ast: &mut Ast, nodep: NodeId) {" % fn]
    for l in lines:
        l = l.strip()
        if not l:
            continue
        if l == "iterateChildren(nodep);":
            o.append("        self.iterate_children(ast, nodep);")
        elif l.startswith("//"):
            o.append("        " + l)
        else:
            m = re.match(r"iterateAndNextNull\(nodep->(\w+)\(\)\);$", l)
            if m:
                o.append('        let child = ax::opt(ast, nodep, "%s");' % m.group(1))
                o.append("        self.iterate_and_next_null(ast, child);")
                continue
            m = re.match(r"if \(match_(\w+)_(\d+)\(nodep\)\) return;$", l)
            if m:
                o.append("        if self.match_%s_%s(ast, nodep) {" % (snake(m.group(1)), m.group(2)))
                o.append("            return;")
                o.append("        }")
                continue
            raise ValueError("unhandled visit line %r in %s" % (l, kind))
    o.append("    }")
    return "\n".join(o)


def main():
    hdr = (
        "// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0\n"
        "//! GENERATED by tools/gen_const_rules.py from Verilator 5.053's V3Const TREEOP tables\n"
        "//! (V3Const.cpp:97-4600 `TREEOP*` comments expanded by astgen).  Do not edit by hand.\n\n"
        "use carc_ast::{Ast, NodeId, NodeKind};\n\n"
        "use super::astx as ax;\n"
        "use super::purity;\n"
        "use super::ConstVisitor;\n\n"
    )
    body = ["impl ConstVisitor<'_> {"]
    for r in rules:
        body.append(gen_rule(r))
        body.append("")
    body.append("}")
    # visits as a macro expanded inside `impl Visitor for ConstVisitor`
    vis = ["", "/// The `visit` overrides for every TREEOP class, expanded in the `Visitor` impl.",
           "macro_rules! treeop_visit_overrides {", "    () => {"]
    skipped = []
    for kind, lines in visits:
        if kind == "Node":
            continue
        vis.append(gen_visit(kind, lines))
    vis.append("    };")
    vis.append("}")
    vis.append("pub(super) use treeop_visit_overrides;")
    open(out_path, "w").write(hdr + "\n".join(body) + "\n" + "\n".join(vis) + "\n")
    print("rules:", len(rules), "visits:", len(visits) - 1)


main()
