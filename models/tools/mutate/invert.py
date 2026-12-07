#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Source-level "invert the guard" mutants of the report sites of the bus-family checkers (see tools/mutate/invert.sh).

A report site is a call `.v(` / `.viol(` / `.error(` in a funnel file listed in gen_targets.py. Its guard is the innermost enclosing block, when that
block is the body of `if <cond> {` / `else if <cond> {`; the mutant replaces `<cond>` by `!(<cond>)`, so the checker reports on legal traffic and misses
the violation. A site whose innermost block is not such an `if` (a match arm, `if let`, a let-chain, a loop body, a bare `else`, a `let ... else`)
is not mechanically invertible and is listed as skipped with its reason.

  invert.py list <crate>                       one line per site: <file>|<line>|<inv|skip:reason>|<condition>
  invert.py apply <crate-src-root> <file> <line>  rewrite the file in place (the caller restores it from a pristine copy)
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
FUNNELS = {
    "amba": ["check.rs", "chi.rs", "ace.rs", "ahb/check.rs", "apb.rs", "stream.rs", "ace_sys.rs", "chi_sys.rs", "chi_nodes.rs", "ace_pin.rs"],
    "wishbone": ["check.rs"],
    "avalon": ["mm/check.rs", "credit.rs", "st.rs", "irq.rs"],
    "tilelink": ["check.rs", "net.rs"],
}


def strip_nontoken(text):
    """Blank out comments, string and char literals (same length) so brace scanning is not fooled."""
    out = list(text)
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            for k in range(i, j):
                out[k] = " "
            i = j
        elif text.startswith("/*", i):
            j = text.find("*/", i)
            j = n if j < 0 else j + 2
            for k in range(i, j):
                if out[k] != "\n":
                    out[k] = " "
            i = j
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            for k in range(i + 1, min(j, n)):
                if out[k] != "\n":
                    out[k] = " "
            i = j + 1
        elif c == "'" and re.match(r"'(\\.|[^\\'])'", text[i:i + 4]):
            m = re.match(r"'(\\.|[^\\'])'", text[i:i + 4])
            for k in range(i + 1, i + m.end() - 1):
                out[k] = " "
            i += m.end()
        else:
            i += 1
    return "".join(out)


def guard(text, clean, pos):
    """Return (status, start, end) of the condition text of the innermost enclosing block of the call at pos."""
    depth = 0
    i = pos - 1
    while i >= 0:
        c = clean[i]
        if c == "}":
            depth += 1
        elif c == "{":
            if depth == 0:
                break
            depth -= 1
        i -= 1
    if i < 0:
        return ("skip:no enclosing block", 0, 0)
    # the header: from the previous statement boundary to the '{'
    j = i - 1
    while j >= 0 and clean[j] not in ";{}":
        j -= 1
    header = clean[j + 1:i]
    m = re.match(r"(\s*)((?:else\s+)?if)\s", header)
    if not m:
        kind = header.strip().split()[0] if header.strip() else "block"
        return ("skip:block header is `%s`" % kind[:20], 0, 0)
    cond_start = j + 1 + m.end()
    cond = clean[cond_start:i]
    if re.search(r"\blet\b", cond):
        return ("skip:if-let / let-chain", 0, 0)
    # the match arm `=> if ...` has no brace: header handled above only for braces; the condition must not contain an unbalanced `=>`
    if "=>" in cond:
        return ("skip:match arm", 0, 0)
    return ("inv", cond_start, i)


def sites(crate, f):
    src = os.path.join(ROOT, "crates", crate, "src", f)
    text = open(src).read()
    clean = strip_nontoken(text)
    pat = r"\.(?:error)\(" if f in ("ace_sys.rs", "chi_sys.rs", "chi_nodes.rs", "ace_pin.rs") else r"\.(?:v|viol)\("
    for m in re.finditer(pat, clean):
        yield text.count("\n", 0, m.start()) + 1, m.start(), text, clean


def main():
    mode = sys.argv[1]
    if mode == "list":
        crate = sys.argv[2]
        for f in FUNNELS[crate]:
            for line, pos, text, clean in sites(crate, f):
                st, a, b = guard(text, clean, pos)
                cond = " ".join(text[a:b].split()) if st == "inv" else ""
                print("%s|%d|%s|%s" % (f, line, st, cond))
    elif mode == "apply":
        root, f, line = sys.argv[2], sys.argv[3], int(sys.argv[4])
        path = os.path.join(root, f)
        text = open(path).read()
        clean = strip_nontoken(text)
        pat = r"\.(?:error)\(" if f in ("ace_sys.rs", "chi_sys.rs", "chi_nodes.rs", "ace_pin.rs") else r"\.(?:v|viol)\("
        for m in re.finditer(pat, clean):
            if text.count("\n", 0, m.start()) + 1 == line:
                st, a, b = guard(text, clean, m.start())
                if st != "inv":
                    sys.exit("not invertible: " + st)
                open(path, "w").write(text[:a] + "!(" + text[a:b].rstrip() + ") " + text[b:])
                return
        sys.exit("no report call at %s:%d" % (f, line))


main()
