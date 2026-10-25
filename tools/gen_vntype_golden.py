#!/usr/bin/env python3
# SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
"""Run the real Verilator `astgen` on the reference headers and record its type-id
order as crates/carc-ast/tests/vntype_golden.txt (the independent oracle for
tests/spec.rs).  The reference tree is only read; astgen writes into a temp dir.

Usage: uv run tools/gen_vntype_golden.py [--src DIR] [--out FILE]
"""
import argparse
import os
import re
import subprocess
import sys
import tempfile


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", default="/root/verilator-og-reference/src")
    ap.add_argument("--out", default="crates/carc-ast/tests/vntype_golden.txt")
    a = ap.parse_args()
    with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR")) as tmp:
        cmd = [sys.executable, "-B", a.src + "/astgen", "-I", a.src]
        for h in ("DType", "Expr", "Other", "Stmt"):
            cmd += ["--astdef", "V3AstNode%s.h" % h]
        cmd += ["--dfgdef", "V3DfgVertices.h", "--classes"]
        subprocess.run(cmd, cwd=tmp, check=True, env=dict(os.environ, PYTHONDONTWRITEBYTECODE="1"))
        txt = open(tmp + "/V3Ast__gen_type_enum.h", encoding="utf8").read()
    en = txt.split("enum en : uint16_t {")[1].split("};")[0]
    bounds = txt.split("enum bounds : uint16_t {")[1].split("};")[0]
    num = int(re.search(r"NUM_TYPES\(\) \{ return (\d+); \}", txt).group(1))
    out = ["# Oracle: output of Verilator src/astgen (V3Ast__gen_type_enum.h); see tools/gen_vntype_golden.py",
           "num_types %d" % num]
    for name, v in re.findall(r"(\w+) = (\d+),", en):
        out.append("leaf %s %s" % (v, name))
    first = {}
    last = {}
    for kind, name, v in re.findall(r"\b(first|last)(\w+?)\s*= (\d+),", bounds):
        (first if kind == "first" else last)[name] = v
    for name in first:
        out.append("group %s %s %s" % (name, first[name], last[name]))
    open(a.out, "w").write("\n".join(out) + "\n")
    print("leaves=%d groups=%d" % (len(re.findall(r"= \d+,", en)), len(first)))


if __name__ == "__main__":
    main()
