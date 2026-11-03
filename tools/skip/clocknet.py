#!/usr/bin/env python3
"""clocknet.py <generated main.rs> <skip-out from inst_skip.py>

The clock network of a generated crate: the comb units on a path from a clock root (a trigger source
no comb unit writes) to a trigger source (a variable `static_eval` samples for an edge). Prints how
many unit evaluations they account for (from the `u <n> <same> <diff>` lines) and how many of
those had every input equal to its value at the unit's previous run.
"""
import re
import sys

s = open(sys.argv[1]).read()
cnt = {}
for l in open(sys.argv[2]):
    t = l.split()
    if t and t[0] == "u":
        cnt[int(t[1])] = (int(t[2]), int(t[3]))

ref = re.compile(r"s\.g(\d+)\.v(\d+)")
reads, writes = {}, {}
for m in re.finditer(r"^pub fn u0_(\d+)\(s: &mut D0\) \{\n(.*?)\n\}\n", s, re.M | re.S):
    n = int(m.group(1))
    r, w = set(), set()
    for line in m.group(2).split("\n"):
        wm = re.match(r"\s*s\.g(\d+)\.v(\d+)(\[[^=]*\])? (?:[-+*|&^]|<<|>>)?= ", line)
        rest = line
        if wm:
            w.add(int(wm.group(2)))
            rest = line[wm.end() :]
        for x in ref.finditer(rest):
            r.add(int(x.group(2)))
    reads[n], writes[n] = r - w, w

comb = set()
for m in re.finditer(r"^pub\(crate\) fn dc(\d+)\(s: &mut D0, k: &mut Kernel<World>\) \{ (.*) \}$", s, re.M):
    for u in re.finditer(r"u0_(\d+)\(s\)", m.group(2)):
        comb.add(int(u.group(1)))

trig = set()
for m in re.finditer(r"let t\d+; \{ let c = (.*?) as u8\);", s):
    for x in ref.finditer(m.group(1)):
        trig.add(int(x.group(2)))

wr_by = {}
for u in comb:
    for v in writes.get(u, ()):
        wr_by.setdefault(v, set()).add(u)
roots = {v for v in trig if v not in wr_by}
# forward from the roots
fwd_vars = set(roots)
fwd_units = set()
changed = True
while changed:
    changed = False
    for u in comb:
        if u not in fwd_units and reads[u] & fwd_vars:
            fwd_units.add(u)
            new = writes[u] - fwd_vars
            if new:
                fwd_vars |= new
            changed = True
# backward from the trigger sources
bwd_vars = set(trig)
bwd_units = set()
changed = True
while changed:
    changed = False
    for u in comb:
        if u not in bwd_units and writes[u] & bwd_vars:
            bwd_units.add(u)
            new = reads[u] - bwd_vars
            if new:
                bwd_vars |= new
            changed = True
net = fwd_units & bwd_units
tot = sum(a + b for a, b in cnt.values())
cn = sum(sum(cnt.get(u, (0, 0))) for u in net)
sk = sum(cnt.get(u, (0, 0))[0] for u in net)
print(f"comb units {len(comb)}; trigger sources {len(trig)} (roots {len(roots)}); clock-network units {len(net)}")
print(f"unit evaluations: total {tot}; clock network {cn} = {100.0*cn/tot:.1f}%; of those with unchanged inputs {sk} = {100.0*sk/cn if cn else 0:.1f}%")
