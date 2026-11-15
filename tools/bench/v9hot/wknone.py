import sys, re, collections
P = sys.argv[1]; N = int(sys.argv[2]) if len(sys.argv) > 2 else 20
cnt = {}
for l in open(P + ".wk.wake"):
    i, x = l.split(); cnt[int(i)] = int(x)
cm = {}
for l in open(P + ".cl"):
    m = re.match(r"c (\d+) steps (\d+)-(\d+) (.*) w ?(.*)", l.rstrip("\n"))
    if m: cm[int(m[1])] = (m[4], m[5])
rows = []
for l in open(P + ".wk"):
    m = re.match(r"c (\d+) base (\d+) steps (\d+)-(\d+) sr (\d) r ?(.*)", l.rstrip("\n"))
    c, base = int(m[1]), int(m[2])
    none = sum(cnt.get(base + 1 + 0 * 3 + st, 0) for st in range(3))
    wasted_none = cnt.get(base + 1 + 2, 0)
    runs = cnt.get(base, 0)
    rows.append((wasted_none, c, runs, int(m[4]) - int(m[3]), m[6]))
rows.sort(reverse=True)
tot = sum(r[0] for r in rows)
print("none&wasted total", tot)
acc = 0
for w, c, runs, n, rd in rows[:N]:
    acc += w
    names = [e.split("|")[1] for e in re.split(r", (?=\d+\|)", rd)]
    print("c%d runs=%d none-wasted=%d (%.1f%%) steps=%d reads=%d: %s ... | writes: %s" % (c, runs, w, 100*acc/tot, n, len(names), ",".join(n.split(".")[-2]+"."+n.split(".")[-1] for n in names[:4]), " ".join(x.split(".")[-1] for x in cm.get(c, ("", ""))[1].split()[:4])))
