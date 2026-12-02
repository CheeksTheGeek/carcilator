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
import anchors  # noqa: E402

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
# id prefixes whose rules still take the group anchor of spec.py (the per-rule conversion in progress); empty when every rule has its own anchor
LEGACY = set()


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
            if TOC.search(l):
                continue   # contents / list-of-figures lines are not specification text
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


def find(rx, rev, nth=0, pos=False):
    """(count, first match text) of regex in the revision's normalised text."""
    _, joined = load(rev)
    ms = list(re.finditer(rx, joined, re.I))
    if not ms:
        return (0, "", -1) if pos else (0, "")
    m = ms[min(nth, len(ms) - 1)]
    # a sentence ends at ". " and a bullet of a list (the normative unit of the lists) at the next bullet mark
    lo = max(0, m.start() - 150)
    ends = [x.end() for x in re.finditer(r"\. |[\u2022\u25e6\u25aa\u2666\u25a0\u25ba\uf000-\uf0ff] | o (?=[A-Z])", joined[lo:m.start()])]
    a = lo + ends[-1] if ends else (m.start() if joined[m.start()].isupper() else max(0, m.start() - 60))
    nx = re.search(r"\. |(?<= )[\u2022\u25e6\u25aa\u2666\u25a0\u25ba\uf000-\uf0ff](?= )| o (?=[A-Z])", joined[m.end():m.end() + 150])
    b = m.end() + nx.start() + (1 if nx.group().startswith(".") else 0) if nx else min(len(joined), m.end() + 60)
    t = joined[a:b].strip()
    return (len(ms), t, lo + (ends[-1] if ends else 0)) if pos else (len(ms), t)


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


def cat(i):
    return "CHK-TL" if i.startswith("CHK-TL:") else i.split("-")[0]


ATTR = re.compile(r"\s(?:RO|RW|RW1C|RWS|RW1CS|ROS|HwInit|RsvdP)(?=\s)")
BITLOC = re.compile(r"^\d+(?::\d+)?\s+(?=[A-Z])")


def tidy(q):
    """A stored quote without the layout noise of the register tables (the attribute column that interleaves a description, the leading bit location)."""
    q = re.sub(r"\s+(?:\d+\s+)?PCI Express Base Specification,? Rev.*$", "", q, flags=re.I)
    return BITLOC.sub("", ATTR.sub("", q)).strip()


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
    used_ov = set()
    errs = []
    topics = {}
    for t in spec.TOPICS:
        topics[t["key"]] = t
    out = []
    evid = []
    sent_of = {}   # intro quote sentence -> ids ; (rev, change quote sentence) -> ids
    anch_of = {}   # anchor regex -> ids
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
        for i in hit:
            ov = anchors.A.get(i, {})
            used_ov.add(i)
            intro = int(ov.get("intro", ru["intro"]).replace(".", ""))
            gone = int(ru["gone"].replace(".", "")) if ru.get("gone") else None
            eff = int(ov["eff"].replace(".", "")) if ov.get("eff") else int(ru["eff"].replace(".", "")) if ru.get("eff") and "intro" not in ov else intro
            exp = dict(t.get("explicit", {}))
            exp.update(ru.get("explicit", {}))
            exp.update({int(k[1:]): v for k, v in ov.get("explicit", {}).items()})
            cl = []
            for r in REVS:
                if r < intro or (gone is not None and r >= gone):
                    cl.append("")
                else:
                    cl.append(clause(t["rx"], r, exp))
            for r, c in zip(REVS, cl):
                if r >= intro and (gone is None or r < gone) and not c:
                    errs.append("topic %s: no clause in %s for %s" % (ru["topic"], LABEL[r], i))
            quote = ""
            counts = []
            own = ov.get("rx")
            feat = ov.get("feature")
            legacy = ru.get("anchor")
            anchor = own or feat or (legacy if cat(i) in LEGACY else None)
            if legacy and not own and not feat and cat(i) not in LEGACY:
                errs.append("%s: group anchor only, no per-rule anchor (tools/pcie-rev/anchors.py)" % i)
            if anchor:
                qpos = None
                for r in REVS:
                    n, q, ps = find(anchor, r, ov.get("nth", 0), True)
                    counts.append(n)
                    if r == intro:
                        quote = q
                        qpos = (r, ps)
                first = next((r for r, n in zip(REVS, counts) if n), None)
                if not quote and first:
                    _, q, ps = find(anchor, first, ov.get("nth", 0), True)
                    quote = LABEL[first] + ": " + q
                    qpos = (first, ps)
                if first != intro:
                    msg = "anchor of %s first matches in %s, intro says %s (%s)" % (i, LABEL.get(first, "never"), LABEL[intro], counts)
                    (errs if strict else evid).append(msg)
                evid.append("%-34s %s %s" % (i[:34], " ".join("%4d" % n for n in counts), ru["topic"]))
                if own:
                    anch_of.setdefault((own, ov.get("nth", 0)), []).append(i)
                    sent_of.setdefault(("intro", qpos, re.sub(r"^\d\.\d: ", "", quote)), []).append(i)
            chg = []
            for c in ov["chg"] if "chg" in ov else ru.get("chg", []):
                r = int(c[0].replace(".", ""))
                if len(c) > 3 and c[3] == "removed":
                    prev = REVS[REVS.index(r) - 1]
                    n, q = find(c[2], prev)
                    n2, _ = find(c[2], r)
                    if not n or n2:
                        errs.append("removal of %s in %s: text must be in %s and not in %s (%d, %d)" % (i, c[0], LABEL[prev], c[0], n, n2))
                    q = LABEL[prev] + ": " + q
                else:
                    n, q = find(c[2], r)
                    if not n:
                        errs.append("change of %s in %s: regex %r does not match" % (i, c[0], c[2]))
                if "chg" in ov or len(hit) == 1:
                    sent_of.setdefault(("chg" + c[0], q), []).append(i)
                chg.append((r, c[1], q[:150], c[2]))
            if cl[5] and cats.get(i) in ("specphy", "l0plink", "retltssm", "retfwd", "flit", "cfg") and not clause_ok(cl[5], cites.get(i, "")) and not ru.get("clause_waive") and not ov.get("clause_waive"):
                errs.append("6.0 clause %s of %s is not among the cited sections: %s" % (cl[5], i, cites.get(i, "")))
            if feat:
                assert ru.get("kind", "base") in ("pipe", "vendor"), "%s: feature evidence is for PIPE / interface-guide rules only" % i
            out.append((i, ru.get("kind", "base"), intro, gone, eff, t["key"], cl, ov.get("note", ru.get("note", "")), "" if feat else tidy(quote)[:150], chg, own or "", tidy(quote)[:150] if feat else "", ov.get("nth", 0)))
    # one rule, one sentence: a sentence (or an anchor) shared by two rules must be declared (anchors.SHARED) with the reason
    declared = [set(g[0]) for g in anchors.SHARED]
    for k, v in list(sent_of.items()) + [(("anchor", a), v) for a, v in anch_of.items()]:
        if len(v) > 1 and not any(set(v) <= g for g in declared):
            errs.append("rules %s share one %s (%s): anchor each to its own sentence or declare them in anchors.SHARED" % (", ".join(v), k[0], str(k[-1])[:70]))
    for g in anchors.SHARED:
        for i in g[0]:
            if i not in anchors.A:
                errs.append("SHARED names %s, which has no anchor" % i)
    for i in anchors.A:
        if i not in assigned:
            errs.append("anchors.py names %s, which is not a rule" % i)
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
    shared_of = {i: sorted(set(g[0]) - {i}) for g in anchors.SHARED for i in g[0]}
    for (i, kind, intro, gone, eff, tkey, cl, note, quote, chg, anchor, featq, nth) in sorted(out, key=lambda x: x[0]):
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
        o.append("        anchor: %s," % rs(anchor))
        o.append("        feature: %s," % rs(featq))
        o.append("        nth: %d," % nth)
        o.append("        shared: &[%s]," % ", ".join(rs(x) for x in shared_of.get(i, [])))
        if chg:
            o.append("        changes: &[")
            for r, what, q, rxs in chg:
                o.append("            Change { rev: %s, what: %s, quote: %s, anchor: %s }," % (VARIANT[r], rs(what), rs(q), rs(rxs)))
            o.append("        ],")
        else:
            o.append("        changes: &[],")
        o.append("    },")
    o.append("];")
    path = os.path.join(ROOT, "crates/pcie-rev/src/data.rs")
    with open(path, "w") as f:
        f.write("\n".join(o) + "\n")
    print("wrote %s: %d rules" % (path, len(out)))


if __name__ == "__main__":
    main()
