#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generates crates/pcie-rev/src/data.rs (the per-rule version history) from tools/pcie-rev/spec.py and the Base Specification text
extracts (outside git: /mnt/ssd/carc-models-specs/pcie-base).

For every rule the spec file names a topic (a section heading looked up in each revision: the clause of the rule in that revision), the
revision that introduced the rule and an anchor regex, one characteristic sentence of the rule's text. The generator checks the anchor
against the text of every revision: it must be present in the introducing revision and absent before it (the evidence of the `intro` entry);
`--strict` makes a disagreement an error. The first match in the introducing revision is the (short) quote stored with the rule.
Every change entry carries a regex that must match in the revision it names; its first match is the stored quote.

Usage: python3 -I tools/pcie-rev/gen.py [--strict] [--report]   (writes the data file; --report prints the evidence matrix)
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
import spec  # noqa: E402

BASE = "/mnt/ssd/carc-models-specs/pcie-base"
FILES = {
    10: BASE + "/versions/base-Revision10.txt",
    20: BASE + "/versions/base-Revision20.txt",
    30: BASE + "/versions/base-Revision30.txt",
    40: BASE + "/versions/base-Revision40.txt",
    50: BASE + "/versions/base-Revision50.txt",
    60: BASE + "/tl/pcie6.txt",
}
REVS = [10, 20, 30, 40, 50, 60]
VARIANT = {10: "V1_0", 20: "V2_0", 30: "V3_0", 40: "V4_0", 50: "V5_0", 60: "V6_0"}
LABEL = {10: "1.0", 20: "2.0", 30: "3.0", 40: "4.0", 50: "5.0", 60: "6.0"}
HEAD = re.compile(r"^\s{0,12}(?:\d{1,2}\s{1,8}(?=\d+\.\d))?(\d{1,2}(?:\.\d{1,3}){1,6})\.?\s{1,40}([A-Za-z][^\n]{2,90}?)\s*§?\s*$")
TOC = re.compile(r"\.{4,}\s*\d+\s*$")
MARGIN = re.compile(r"^\s*(?:5|10|15|20|25|30|35|40|45|50|55|60)(?=\s{2,}\S)")

_cache = {}


def load(rev):
    if rev not in _cache:
        with open(FILES[rev], encoding="utf-8", errors="replace") as f:
            raw = f.read().split("\n")
        heads = []
        out = []
        for i, l in enumerate(raw):
            m = HEAD.match(l)
            if m and not TOC.search(l):
                heads.append((m.group(1), m.group(2).strip(), i))
            out.append(MARGIN.sub("", l))
        joined = re.sub(r"\s+", " ", " ".join(out))
        _cache[rev] = (heads, joined)
    return _cache[rev]


def clause(topic_rx, rev, explicit=None):
    if explicit and rev in explicit:
        return explicit[rev]
    heads, _ = load(rev)
    rx = re.compile(topic_rx, re.I)
    for num, title, _ in heads:
        if rx.search(title):
            return num
    return ""


def find(rx, rev):
    """(count, first match text) of regex in the revision's normalised text."""
    _, joined = load(rev)
    ms = list(re.finditer(rx, joined, re.I))
    if not ms:
        return 0, ""
    m = ms[0]
    a = joined.rfind(". ", max(0, m.start() - 150), m.start())
    a = a + 2 if a >= 0 else max(0, m.start() - 60)
    b = joined.find(". ", m.end(), m.end() + 150)
    b = b + 1 if b >= 0 else min(len(joined), m.end() + 60)
    t = joined[a:b].strip()
    return len(ms), t


def load_cites():
    c = {}
    with open(os.path.join(HERE, "ids.txt")) as f:
        for l in f:
            parts = l.rstrip("\n").split("|")
            if len(parts) >= 3:
                c[parts[1]] = parts[2]
    return c


def load_cats():
    c = {}
    with open(os.path.join(HERE, "ids.txt")) as f:
        for l in f:
            parts = l.rstrip("\n").split("|")
            if len(parts) >= 2:
                c[parts[1]] = parts[0]
    return c


def cited_sections(cite):
    cite = re.sub(r"\b(Base|Rev|Revision)\s+\d\.\d", "", cite)
    return re.findall(r"(?<![\w.\-])(\d+(?:\.\d+)+)(?![\d\-])", cite)


def clause_ok(c60, cite):
    ss = cited_sections(cite)
    if not ss or not c60:
        return True
    return any(x == c60 or x.startswith(c60 + ".") or c60.startswith(x + ".") for x in ss)


def rs(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def main():
    strict = "--strict" in sys.argv
    report = "--report" in sys.argv
    if "--topics" in sys.argv:
        for t in spec.TOPICS:
            print("%-9s %-46s %s" % (t["key"], t["title"][:46], " ".join("%-12s" % (clause(t["rx"], r, t.get("explicit")) or "-") for r in REVS)))
        return
    ids = spec.load_ids()
    cites = load_cites()
    cats = load_cats()
    assigned = {}
    errs = []
    topics = {}
    for t in spec.TOPICS:
        topics[t["key"]] = t
    out = []
    evid = []
    for ru in spec.RULES:
        rx = re.compile(ru["ids"])
        hit = [i for i in ids if rx.fullmatch(i)]
        if not hit:
            errs.append("assignment matches no id: %s" % ru["ids"])
        for i in hit:
            if i in assigned:
                errs.append("id %s assigned twice (%s, %s)" % (i, assigned[i], ru["ids"]))
            assigned[i] = ru["ids"]
        t = topics[ru["topic"]]
        intro = int(ru["intro"].replace(".", ""))
        gone = int(ru["gone"].replace(".", "")) if ru.get("gone") else None
        eff = int(ru["eff"].replace(".", "")) if ru.get("eff") else intro
        exp = dict(t.get("explicit", {}))
        exp.update(ru.get("explicit", {}))
        cl = []
        for r in REVS:
            if r < intro or (gone is not None and r >= gone):
                cl.append("")
            else:
                cl.append(clause(t["rx"], r, exp))
        for r, c in zip(REVS, cl):
            if r >= intro and (gone is None or r < gone) and not c:
                errs.append("topic %s: no clause in %s for %s" % (ru["topic"], LABEL[r], ru["ids"]))
        quote = ""
        counts = []
        anchor = ru.get("anchor")
        if anchor:
            for r in REVS:
                n, q = find(anchor, r)
                counts.append(n)
                if r == intro:
                    quote = q
            first = next((r for r, n in zip(REVS, counts) if n), None)
            if not quote and first:
                quote = LABEL[first] + ": " + find(anchor, first)[1]
            if first != intro and not ru.get("anchor_late_ok"):
                msg = "anchor of %s first matches in %s, intro says %s (%s)" % (ru["ids"], LABEL.get(first, "never"), LABEL[intro], counts)
                (errs if strict else evid).append(msg)
            evid.append("%-34s %s %s" % (ru["ids"][:34], " ".join("%4d" % n for n in counts), ru["topic"]))
        chg = []
        for c in ru.get("chg", []):
            r = int(c[0].replace(".", ""))
            if len(c) > 3 and c[3] == "removed":
                prev = REVS[REVS.index(r) - 1]
                n, q = find(c[2], prev)
                n2, _ = find(c[2], r)
                if not n or n2:
                    errs.append("removal of %s in %s: text must be in %s and not in %s (%d, %d)" % (ru["ids"], c[0], LABEL[prev], c[0], n, n2))
                q = LABEL[prev] + ": " + q
            else:
                n, q = find(c[2], r)
                if not n:
                    errs.append("change of %s in %s: regex %r does not match" % (ru["ids"], c[0], c[2]))
            chg.append((r, c[1], q[:150]))
        for i in hit:
            if cl[5] and cats.get(i) in ("specphy", "l0plink", "retltssm", "retfwd", "flit", "cfg") and not clause_ok(cl[5], cites.get(i, "")) and not ru.get("clause_waive"):
                errs.append("6.0 clause %s of %s is not among the cited sections: %s" % (cl[5], i, cites.get(i, "")))
        for i in hit:
            out.append(
                (
                    i,
                    ru.get("kind", "base"),
                    intro,
                    gone,
                    eff,
                    t["key"],
                    cl,
                    ru.get("note", ""),
                    quote[:150],
                    chg,
                )
            )
    for i in ids:
        if i not in assigned:
            errs.append("id %s has no assignment" % i)
    if report:
        print("\n".join(evid))
    if errs:
        print("\n".join(errs))
        sys.exit(1)
    # topics -> descriptions
    o = []
    o.append("// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.")
    o.append("// GENERATED by tools/pcie-rev/gen.py from tools/pcie-rev/spec.py and the Base Specification text extracts; do not edit.")
    o.append("use crate::{Change, Hist, Kind, SpecRev::*};")
    o.append("")
    o.append("pub const HISTORY: &[Hist] = &[")
    for (i, kind, intro, gone, eff, tkey, cl, note, quote, chg) in sorted(out, key=lambda x: x[0]):
        o.append("    Hist {")
        o.append("        id: %s," % rs(i))
        o.append("        kind: Kind::%s," % kind.capitalize())
        o.append("        intro: %s," % VARIANT[intro])
        o.append("        eff: %s," % VARIANT[eff])
        o.append("        gone: %s," % ("Some(%s)" % VARIANT[gone] if gone else "None"))
        o.append("        topic: %s," % rs(topics[tkey]["title"]))
        o.append("        clause: [%s]," % ", ".join(rs(c) for c in cl))
        o.append("        note: %s," % rs(note))
        o.append("        quote: %s," % rs(quote))
        if chg:
            o.append("        changes: &[")
            for r, what, q in chg:
                o.append("            Change { rev: %s, what: %s, quote: %s }," % (VARIANT[r], rs(what), rs(q)))
            o.append("        ],")
        else:
            o.append("        changes: &[],")
        o.append("    },")
    o.append("];")
    path = os.path.join(ROOT, "crates/pcie-rev/src/data.rs")
    with open(path, "w") as f:
        f.write("\n".join(o) + "\n")
    print("wrote %s: %d rules" % (path, len(out)))


main()
