#!/usr/bin/env python3
# (lane v9-noop) classification of the cluster runs of a CARC_PROF_CL + CARC_PROF_WAKE run: wkclass.py <prefix>; wknone.py <prefix> [n] lists the clusters of the runs whose inputs did not change
# wk.py PREFIX : classify the cluster runs of a CARC_PROF_CL+CARC_PROF_WAKE run
import sys, re, collections
P = sys.argv[1]
cnt = {}
for l in open(P + ".wk.wake"):
    i, x = l.split(); cnt[int(i)] = int(x)
cl = {}
for l in open(P + ".cl.counts"):
    f = l.split(); cl[int(f[0])] = tuple(map(int, f[1:]))
clusters = {}
sr = {}
for l in open(P + ".wk"):
    m = re.match(r"c (\d+) base (\d+) steps (\d+)-(\d+) sr (\d) r ?(.*)", l.rstrip("\n"))
    c, base, lo, hi, rest = int(m[1]), int(m[2]), int(m[3]), int(m[4]), m[6]
    sr[c] = int(m[5])
    rs = []
    # entries "v|name|bits|(lo,hi),(lo,hi)," separated by ", "
    for e in re.split(r", (?=\d+\|)", rest):
        if not e: continue
        v, name, bits, iv = e.split("|", 3)
        rs.append((int(v), name, int(bits), iv))
    clusters[c] = (base, lo, hi, rs)
CLS = ["none", "slice", "real", "first"]; ST = ["out-changed", "unmarked-only", "wasted"]
tot = collections.Counter()
for c, (base, lo, hi, rs) in clusters.items():
    runs = cnt.get(base, 0)
    for cls in range(4):
        for st in range(3):
            tot[(cls, st)] += cnt.get(base + 1 + cls * 3 + st, 0)
    tot["runs"] += runs
    tot["steps"] += runs * (hi - lo)
R = tot["runs"]
print("runs", R, "(cl.counts runs %d changed %d)" % (sum(v[0] for v in cl.values()), sum(v[1] for v in cl.values())))
print("%-6s | %12s %12s %12s" % ("cls", *ST))
for cls in range(4):
    print("%-6s | " % CLS[cls] + " ".join("%12d (%5.2f%%)" % (tot[(cls, st)], 100 * tot[(cls, st)] / R) for st in range(3)))
w = sum(tot[(cls, 2)] for cls in range(4)); print("wasted total %d = %.2f%%; unmarked-only %d" % (w, 100 * w / R, sum(tot[(cls, 1)] for cls in range(4))))
# wasted, real class: sole-var attribution
sole = collections.Counter(); solename = collections.Counter(); multi = 0
for c, (base, lo, hi, rs) in clusters.items():
    wr = cnt.get(base + 1 + 2 * 3 + 2, 0)
    s_tot = 0
    for k, (v, name, bits, iv) in enumerate(rs):
        b = base + 13 + 6 * k
        sw = cnt.get(b + 5, 0)  # sole real & wasted
        if sw:
            sole[(("wide" if bits > 128 else "narrow"), name.split("#")[1] if "#" in name else "2s")] += sw
            leaf = re.sub(r"\[\d+\]", "[]", name).split(".")[-1]
            solename[name.split("#")[0]] += sw
            s_tot += sw
    multi += wr - s_tot
print("wasted real: sole-var %d, several %d" % (sum(sole.values()), multi))
for k, v in sole.most_common(): print("  sole", k, v)
print("top sole variables (wasted):")
for k, v in solename.most_common(25): print("  %9d %s" % (v, k))
# per-cluster concentration of wasted
pc = sorted(((sum(cnt.get(base + 1 + cls * 3 + 2, 0) for cls in range(4)), c) for c, (base, *_r) in clusters.items()), reverse=True)
acc = 0
print("wasted by cluster rank:", end=" ")
for n in (10, 50, 100, 200, 500):
    print("top%d=%.1f%%" % (n, 100 * sum(x for x, _ in pc[:n]) / max(w, 1)), end=" ")
print()
# cluster size histogram of the wasted
sz = collections.Counter()
for c, (base, lo, hi, rs) in clusters.items():
    sz[(hi - lo)] += sum(cnt.get(base + 1 + cls * 3 + 2, 0) for cls in range(4))
print("wasted by cluster size (steps):", sorted(sz.items())[:20])

# none class by self-remark clusters
nsr = sum(cnt.get(b + 1 + 0 * 3 + 2, 0) for c, (b, *_x) in clusters.items() if sr[c])
nnsr = sum(cnt.get(b + 1 + 0 * 3 + 2, 0) for c, (b, *_x) in clusters.items() if not sr[c])
print("none&wasted: in self-remark clusters %d, others %d" % (nsr, nnsr))
rsr = sum(cnt.get(b + 1 + 2 * 3 + 2, 0) for c, (b, *_x) in clusters.items() if sr[c])
print("real&wasted in self-remark clusters %d" % rsr)
