#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Authoring probe for per-rule anchors: for rule ids (regex) prints the catalogue description and the best candidate sentences of the
introducing revision's text. Usage: python3 -I tools/pcie-rev/cand.py <id regex> [rev] [n]"""
import math
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import gen  # noqa: E402

STOP = set("the and for with that this from are not shall must when only each than into its any all has have can may one two per rule are was been were their they then also but who which what where while after before via over under same other such these those more less both between within without".split())


def sents(rev):
    _, j = gen.load(rev)
    out = re.split(r"(?<=[.;:])\s+(?=[A-Z(])|\s[\u2022\u25e6\u25aa\u2666\u25a0\u25ba\uf000-\uf0ff]\s|\so\s(?=[A-Z])", j)
    return [s for s in out if 30 < len(s) < 900]


def toks(t):
    return [w for w in re.findall(r"[A-Za-z0-9_./\-]{3,}", t.lower()) if w not in STOP]


def grep():
    rx = re.compile(sys.argv[1][1:], re.I)
    rev = int(sys.argv[2])
    n = int(sys.argv[3]) if len(sys.argv) > 3 else 6
    w = int(sys.argv[4]) if len(sys.argv) > 4 else 300
    k = 0
    for s in sents(rev):
        m = rx.search(s)
        if m:
            a = max(0, m.start() - w // 2)
            print("  - %s" % s[a:a + w])
            k += 1
            if k >= n:
                break
    print("  (%d shown)" % k)


def multi():
    """cand.py ?? <rev> <n> <width> <regex>...   several greps in one call"""
    rev, n, w = int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4])
    ss = sents(rev)
    for q in sys.argv[5:]:
        rx = re.compile(q, re.I)
        print("## " + q)
        k = 0
        for s in ss:
            m = rx.search(s)
            if m:
                a = max(0, m.start() - w // 3)
                print("  - " + s[a:a + w])
                k += 1
                if k >= n:
                    break
        if not k:
            print("  (none)")


def main():
    if sys.argv[1] == "??":
        return multi()
    if sys.argv[1].startswith("?"):
        return grep()
    rx = re.compile(sys.argv[1])
    rev = int(sys.argv[2]) if len(sys.argv) > 2 else None
    n = int(sys.argv[3]) if len(sys.argv) > 3 else 3
    import spec
    cache = {}
    ids = [l.rstrip("\n").split("|") for l in open(os.path.join(HERE, "ids.txt"))]
    for p in ids:
        if not rx.fullmatch(p[1]):
            continue
        # intro of the group rule
        intro = None
        for ru in spec.RULES:
            if re.fullmatch(ru["ids"], p[1]):
                intro = int(ru["intro"].replace(".", ""))
        r = rev or intro
        if r not in cache:
            ss = sents(r)
            df = {}
            for s in ss:
                for w in set(toks(s)):
                    df[w] = df.get(w, 0) + 1
            cache[r] = (ss, df)
        ss, df = cache[r]
        q = set(toks(p[3] + " " + p[1]))
        sc = []
        for s in ss:
            ts = set(toks(s))
            v = sum(math.log(len(ss) / (1 + df.get(w, 0))) for w in q & ts)
            sc.append((v, s))
        sc.sort(reverse=True)
        print("== %s [%s] intro %s | %s | %s" % (p[1], p[0], intro, p[2], p[3][:90]))
        for v, s in sc[:n]:
            print("   %.1f  %s" % (v, s[:200]))


main()
