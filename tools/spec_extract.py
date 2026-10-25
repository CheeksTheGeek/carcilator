#!/usr/bin/env python3
# SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
"""Extract crates/carc-ast/nodes.spec from Verilator's V3AstNode*.h headers.

Derived from tools/recon/ext.py.  The hierarchy rules (class discovery, @astgen
directives, alias handling, type-id ordering) mirror Verilator's `src/astgen`:

  * a class is any `class|struct X ... : public AstY` line (astgen read_types);
  * `@astgen opN := name : [Optional|List][AstKind]`, `alias opN := name`,
    `ptr := m_name : ...`, `makeDfgVertex`;
  * type ids: depth-first, children of a class sorted by (has_children, name),
    so leaves precede abstract siblings and every abstract class owns one
    contiguous leaf-id range (astgen Node.complete()).

Usage:  uv run tools/spec_extract.py [--src DIR] [--recon FILE] [--out FILE]
The reference tree is only read, never modified.
"""

import argparse
import re
import sys

HEADERS = ["V3AstNodeDType.h", "V3AstNodeExpr.h", "V3AstNodeStmt.h", "V3AstNodeOther.h"]

# ---------------------------------------------------------------------------
# C++ field type -> Rust type.  Anything not listed here and not a pointer to
# an Ast node / std container is an "opaque" Verilator value type (an enum or
# small class such as VVarType); it keeps its C++ name and is declared in the
# spec as `opaque <Name>` so the generator can emit a placeholder newtype.

SCALARS = {
    "bool": "bool",
    "int": "i32",
    "uint32_t": "u32",
    "uint64_t": "u64",
    "string": "String",
    "std::string": "String",
    "char": "u8",
}
# Opaque types that are not V-prefixed enums but need a clear Rust-side name.
SPECIAL_OPAQUE = {
    "FileLine*": "FileLineRef",
    "V3Graph*": "V3GraphRef",
    "const VIfaceCaptureTag*": "VIfaceCaptureTagRef",
    "AstAssignCompound::operation": "AssignCompoundOp",
    "operation": "AssignCompoundOp",
}
# Container types that name Ast pointers; the pointee is a NodeId.
CONTAINERS = {
    "std::array<AstCFunc*, VEval::_ENUM_END>": "Vec<Option<NodeId>>",
    "std::map<uint64_t, AstConsArrayItem*>": "BTreeMap<u64, NodeId>",
    "std::set<AstVar*>": "BTreeSet<NodeId>",
    "std::set<std::string>": "BTreeSet<String>",
    "std::vector<std::string>": "Vec<String>",
    "std::vector<uint32_t>": "Vec<u32>",
    "std::unordered_map<const AstConst*, string>": "BTreeMap<NodeId, String>",
    "std::unordered_map<const AstNode*, const AstNodeModule*>": "BTreeMap<NodeId, NodeId>",
    "std::map<VBasicTypeKey, AstBasicDType*>": "BTreeMap<VBasicTypeKey, NodeId>",
    "DetailedMap": "BTreeMap<VBasicTypeKey, NodeId>",  # using DetailedMap = the line above
}
CONTAINER_OPAQUE = {"VBasicTypeKey"}


def rust_type(cpp, opaque):
    """Map a normalised C++ member type to (rust_type); register opaque names."""
    t = " ".join(re.sub(r"\b(const|mutable)\b", " ", cpp).split()) if cpp.startswith(("const std", "mutable std")) else cpp
    if t in CONTAINERS:
        r = CONTAINERS[t]
        for o in CONTAINER_OPAQUE:
            if o in r:
                opaque.add(o)
        return r
    base = re.sub(r"\b(const|mutable)\b", " ", t)
    base = " ".join(base.split())
    base = re.sub(r"::en$", "", base)  # V*Type::en enums are the VFoo type
    if base in SCALARS:
        return SCALARS[base]
    if base in SPECIAL_OPAQUE:
        r = SPECIAL_OPAQUE[base]
        opaque.add(r)
        return r
    if t in SPECIAL_OPAQUE:
        r = SPECIAL_OPAQUE[t]
        opaque.add(r)
        return r
    if re.fullmatch(r"Ast\w+\s*\*", base):
        return "Option<NodeId>"
    if base == "V3Number":
        opaque.add("V3Number")
        return "V3Number"
    if re.fullmatch(r"V[A-Za-z0-9_]+", base) or base in ("FmtType", "DetailedMap"):
        opaque.add(base)
        return base
    sys.exit("spec_extract: no Rust mapping for C++ type %r" % cpp)


# ---------------------------------------------------------------------------
class Node:
    def __init__(self, name, sup, file, line):
        self.name = name
        self.sup = sup  # Node or None (root)
        self.file = file
        self.line = line
        self.subs = []
        self.ops = {}  # n -> (name, monad, kind, legals, private)
        self.aliases = []  # (n, name)
        self.ptrs = []  # (name, monad, kind, legals)
        self.fields = []  # (name, cpp_type, bitfield)
        self.comments = []
        self.dfg = False
        self.final = False
        self.type_id = None
        self.tmin = None
        self.tmax = None
        self.ord = None

    @property
    def leaf(self):
        return not self.subs


def parse_op_type(s):
    """astgen parseOpType: returns (monad, kind, legals) or None."""
    m = re.match(r"^(\w+)\[(.*?)\]$", s)
    if m:
        monad, inner = m.groups()
        if monad not in ("Optional", "List"):
            return None
        k = parse_op_type(inner)
        if not k or k[0]:
            return None
        return monad, k[1], k[2]
    m = re.match(r"^Ast(\w+)<(.*?)>$", s)
    if m:
        return "", m.group(1), re.sub(r"\bAst", "", m.group(2))
    m = re.match(r"^Ast(\w+)$", s)
    if m:
        return "", m.group(1), m.group(1)
    return None


def read_headers(src):
    nodes = {}
    root = Node("Node", None, None, 0)
    nodes["Node"] = root
    for f in HEADERS:
        cur = None
        lines = open(src + "/" + f, encoding="utf8").read().split("\n")
        for i, raw in enumerate(lines):
            line = raw.strip()
            m = re.search(r"^\s*(class|struct)\s*(\S+)", line)
            if m:
                classn = m.group(2)
                ms = re.search(r":\s*public\s+(\S+)", line)
                supern = ms.group(1) if ms else ""
                if re.search("Ast", supern):
                    classn = re.sub(r"^Ast", "", classn)
                    supern = re.sub(r"^Ast", "", supern)
                    cur = Node(classn, nodes[supern], f, i + 1)
                    cur.final = bool(re.search(r"\bfinal\b", line))
                    nodes[supern].subs.append(cur)
                    nodes[classn] = cur
                    j = i + 1
                    while j < len(lines) and re.match(r"^\s*//", lines[j]) and "@astgen" not in lines[j]:
                        t = lines[j].strip()[2:].strip()
                        if t and not t.startswith("dist-ast-dump-suppress"):
                            cur.comments.append(t)
                        j += 1
                    continue
                if raw.startswith("class") or raw.startswith("struct"):
                    cur = None  # a non-AST top-level type ends the previous node
                    continue
            if cur is None:
                continue
            m = re.match(r"^\s*//\s*@astgen\s+(.*)$", line)
            if m:
                decl = re.sub(r"//.*$", "", m.group(1)).strip()
                if decl == "makeDfgVertex":
                    cur.dfg = True
                    continue
                what, _, rest = decl.partition(":=")
                what = " ".join(what.split())
                rest = rest.strip()
                if what.startswith("alias op"):
                    cur.aliases.append((int(what[-1]), rest))
                elif what == "ptr":
                    ident, _, kind = rest.partition(":")
                    k = parse_op_type(kind.strip())
                    assert k, (f, i + 1, decl)
                    cur.ptrs.append((re.sub(r"^m_", "", ident.strip()),) + k)
                elif what in ("op1", "op2", "op3", "op4"):
                    ident, _, kind = rest.partition(":")
                    kind = kind.strip()
                    priv = re.match(r"^private\s+", kind)
                    if priv:
                        kind = kind[priv.end():]
                    k = parse_op_type(kind)
                    assert k, (f, i + 1, decl)
                    cur.ops[int(what[-1])] = (ident.strip(),) + k + (bool(priv),)
                else:
                    sys.exit("unknown @astgen directive: %s:%d %s" % (f, i + 1, decl))
                continue
            # member declaration at class-body indent (4 spaces), incl. bitfields
            code = re.sub(r"//.*$", "", raw).rstrip()
            mm = re.match(
                r"^    ([A-Za-z_][^();=]*?)\s+(m_\w+)\s*(:\s*\d+)?\s*(=[^;]*|\{[^;]*\})?;$", code
            )
            if mm and not code.lstrip().startswith(("static", "using", "return", "friend")):
                cur.fields.append((mm.group(2)[2:], " ".join(mm.group(1).split()), (mm.group(3) or "").replace(" ", "")))
    return nodes


def complete(node, type_id=0, ord_idx=0):
    node.subs.sort(key=lambda n: (bool(n.subs), n.name))
    node.ord = ord_idx
    ord_idx += 1
    if node.leaf:
        node.type_id = type_id
        node.tmin = node.tmax = type_id
        return type_id + 1, ord_idx
    lo = type_id
    for s in node.subs:
        type_id, ord_idx = complete(s, type_id, ord_idx)
    node.tmin, node.tmax = lo, type_id - 1
    return type_id, ord_idx


def preorder(node, out):
    out.append(node)
    for s in node.subs:
        preorder(s, out)
    return out


def load_recon_meanings(path):
    """Meanings written by the recon (used only where the header has no comment)."""
    d = {}
    for l in open(path, encoding="utf8"):
        m = re.match(r"^\s*- \*\*(\w+)\*\*(?: \(abs\))? ?(.*)$", l.rstrip("\n"))
        if not m:
            continue
        segs = [s.strip() for s in re.sub(r"^\| ", "", m.group(2).strip()).split(" | ") if s.strip()]
        for s in segs:
            if re.match(r"^(op[1-4]\b|ptr:|fields:)", s):
                continue
            d[m.group(1)] = s
    return d


ROOT_LINE = 441  # `class AstNode VL_NOT_FINAL {` in V3Ast.h

ARITY = {"": "", "Optional": "?", "List": "*"}


def emit(nodes, recon, out):
    opaque = set()
    ordered = preorder(nodes["Node"], [])
    lines = ["## Root of the hierarchy (AstNode); not a leaf, no ops of its own.",
             "abstract Node : - @ V3Ast.h:%d {" % ROOT_LINE, "}", ""]
    inferred = 0
    nleaf = nabs = 0
    for n in ordered:
        if n.name == "Node":
            continue
        hdr = " ".join(n.comments).strip()
        assert not hdr or n.comments
        if hdr:
            for c in n.comments:
                lines.append("## " + c)
        elif n.name in recon:
            inferred += 1
            lines.append("#? " + recon[n.name])
        kind = "node" if n.leaf else "abstract"
        if n.leaf:
            nleaf += 1
        else:
            nabs += 1
        lines.append("%s %s : %s @ %s:%d {" % (kind, n.name, n.sup.name, n.file, n.line))
        items = []
        if n.dfg:
            items.append("flag makeDfgVertex")
        for k in sorted(n.ops):
            name, monad, kd, legals, priv = n.ops[k]
            ty = legals.replace("|", "|") if legals != kd else kd
            if legals != kd:
                ty = legals  # explicit legal list, e.g. NodeExpr|NodeDType
            items.append("op%d%s %s%s: %s" % (k, ARITY[monad], "private " if priv else "", name, ty))
        for k, a in n.aliases:
            items.append("alias op%d %s" % (k, a))
        for name, monad, kd, legals in n.ptrs:
            ty = legals if legals != kd else kd
            items.append("ptr%s %s: %s" % (ARITY[monad], name, ty))
        for fname, cpp, bits in n.fields:
            rt = rust_type(cpp, opaque)
            items.append('field %s: %s cpp "%s%s"' % (fname, rt, cpp, (" : " + bits[1:]) if bits else ""))
        for it in items:
            lines.append("  " + it)
        lines.append("}")
        lines.append("")
    head = [
        "# nodes.spec -- GENERATED by tools/spec_extract.py from Verilator's V3AstNode*.h.",
        "# Checked in; hand edits are overwritten on re-extraction.  See build.rs for the grammar.",
        "#",
        "#   node <Name> : <Super> @ <header>:<line> { ... }       concrete (leaf) class",
        "#   abstract <Name> : <Super> @ <header>:<line> { ... }   abstract class (VL_NOT_FINAL)",
        "#   op1 x: T | op1? x: T | op1* x: T    required / optional / list child slot",
        "#   alias opN x                         derived-class rename of slot N",
        "#   ptr[?*] x: T                        non-owning link (@astgen ptr)",
        '#   field x: RustType cpp "C++ type"    payload member (m_x)',
        "#   flag makeDfgVertex",
        "#   ## header comment   #? meaning inferred by the recon (header had none)",
        "# Type ids are NOT stored: the generator recomputes astgen's order from the hierarchy.",
        "",
    ]
    for o in sorted(opaque):
        head.append("opaque %s" % o)
    head.append("")
    open(out, "w", encoding="utf8").write("\n".join(head + lines))
    print("concrete=%d abstract=%d (+root) inferred_docs=%d opaque=%d" % (nleaf, nabs, inferred, len(opaque)))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", default="/root/verilator-og-reference/src")
    ap.add_argument("--recon", default=None)
    ap.add_argument("--out", default="crates/carc-ast/nodes.spec")
    a = ap.parse_args()
    nodes = read_headers(a.src)
    complete(nodes["Node"])
    recon = load_recon_meanings(a.recon) if a.recon else {}
    emit(nodes, recon, a.out)


if __name__ == "__main__":
    main()
