#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate tools/tsn/sched_seeds.txt: for every base scenario of tools/tsn/sched.txt (in file order) the variants of seeds 1 .. 20.

Usage: gen_seeds.py [--check]      (--check fails when the committed file differs from what this script generates)

A seed varies, per scenario: the gate control list (class 7 window and cycle time), the credit-based shaper rates, the stream filters / stream gates / flow meters and the stream
handles of the PSFP scenario, the Talker streams (priority, MaxFrameSize, MaxIntervalFrames, class measurement interval), the hold / release windows of the preemption scenario, the
re-configurations, and the traffic (random frames appended to the hand-placed ones). The hand-placed frames are the anchors of the fault runs: they are positioned relative to the
schedule of the variant (the end of a window, the limit of a bucket) so that every fault of the base scenario still has the frame that exposes it; the random frames come after them
or in places that cannot change what an anchor sees. Every variant is a legal scenario of gen_shell.py (whole-column intervals, whole bits per octet time for the shaper slopes).
The gPTP benches take their link delay, the peer's frequency error and offset from plusargs derived from the seed by tools/tsn/run_all.sh.
"""
import random
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
NSEEDS = 20
BASES = ['gcl', 'prio', 'cbs', 'cbsgate', 'psfp', 'talker', 'pre', 'reconf']


def L(*a):
    return ' '.join(str(x) for x in a)


def random_traffic(r, start, n, prios, lens, gap=(0, 60), handle=None, cap=None):
    out = []
    c = start
    for _ in range(n):
        c += max(1, r.randint(*gap))
        p = r.choice(prios)
        ln = r.choice(lens)
        if cap is not None:
            ln = min(ln, cap(p))
        out.append((c, p, ln, handle if handle is not None else 0))
    return out


def _intervals(ops, c):
    """The longest and the shortest contiguous interval, in ns, in which class c is open (and closed) over the cycle of `ops` (list of (mask, ns)); the cycle wraps."""
    total = sum(n for _, n in ops)
    st = [(bool(m >> c & 1), n) for m, n in ops]
    if all(o for o, _ in st):
        return total, 0
    if not any(o for o, _ in st):
        return 0, total
    k = next(i for i in range(len(st)) if st[i][0] != st[i - 1][0])      # rotate to start at a change of state
    st = st[k:] + st[:k]
    runs = []
    for o, n in st:
        if runs and runs[-1][0] == o:
            runs[-1][1] += n
        else:
            runs.append([o, n])
    return max(n for o, n in runs if o), max(n for o, n in runs if not o)


def legal(name, seed, lines, enq):
    """The self-check of a generated scenario: it must be a scenario a Port can finish. Returns (the cooldown in columns the scenario needs, a list of problems).

    * 802.1Q-2022 8.6.8.4: a frame is transmitted only if it fits before the gate of its class closes (the guard band), so a frame longer than the longest open interval of its
      class (in every list the scenario installs) can never be sent and blocks its queue for ever (8.6.6: frames of a class leave in order). Frames beyond queueMaxSDU are discarded
      (8.6.8.3) and do not count.
    * 34.4 (credit-based shaper): a frame of L bits after which the credit is -L (1 - R / 10 Gb/s) waits L (1 - R / 10G) / R before the next one of its class: the run ends only when the
      line was idle for `cool` columns, so cool must exceed the longest wait (a closed gate interval, the credit recovery, or both)."""
    cyc = 0
    cfgs = [[]]
    eff = [0]                                   # the column from which each list is the operational one: the later of the write and the base time
    sdu = {}
    cbs = {}
    cool = 100
    for l in lines:
        w = l.split()
        if w[0] == 'cycle_ns':
            cyc = int(w[1])
        elif w[0] == 'op':
            cfgs[0].append((int(w[1], 16), int(w[2])))
        elif w[0] == 'cfg':
            cfgs.append([])
            eff.append(max(int(w[1]), int(int(w[2]) / 6.4)))
        elif w[0] == 'cop':
            cfgs[-1].append((int(w[1], 16), int(w[2])))
        elif w[0] == 'sdu':
            sdu[int(w[1])] = int(w[2])
        elif w[0] == 'cbs':
            cbs[int(w[1])] = int(w[2])
        elif w[0] == 'cool':
            cool = int(w[1])
    gated = cyc > 0 and cfgs[0]
    problems = []
    need = 0.0                                  # ns
    for (c, p, ln, h) in enq:
        if sdu.get(p) and ln - 22 > sdu[p]:
            continue
        wire = (ln + 20) * 0.8
        wait = 0.0
        if gated:
            # the lists the frame can meet: the one in force when it is queued and every later one
            first = max(i for i in range(len(cfgs)) if eff[i] <= c)
            for ops in cfgs[first:]:
                if not ops:
                    continue
                longest_open, longest_closed = _intervals(ops, p)
                if wire > longest_open:
                    problems.append('frame at column %d (class %d, %d octets, %.1f ns) never fits an open interval (longest %d ns)' % (c, p, ln, wire, longest_open))
                wait = max(wait, longest_closed)
        if p in cbs:
            wait += (ln + 8) * 8 * (1 - cbs[p] / 1e10) / cbs[p] * 1e9
        need = max(need, wait)
    return int(need / 6.4) + 1, problems


def emit(name, seed, lines, enq):
    enq = sorted(enq, key=lambda e: e[0])
    # one frame per column (the reference reports one received / queued frame per clock): a frame that falls on the column of the one before it moves one column later
    fixed = []
    prev = -1
    for (c, p, ln, h) in enq:
        c = max(c, prev + 1)
        fixed.append((c, p, ln, h))
        prev = c
    enq = fixed
    # the self-check: every variant is a scenario a Port can finish (see `legal`); the cooldown is raised to the longest wait it must outlast
    need, problems = legal(name, seed, lines, enq)
    if problems:
        raise SystemExit('%s@%d is not a legal scenario: %s' % (name, seed, '; '.join(problems)))
    lines = [('cool %d' % max(int(l.split()[1]), need + 50) if l.startswith('cool ') else l) for l in lines]
    out = [f'[{name}@{seed}]']
    out += lines
    for (c, p, ln, h) in enq:
        out.append(L('enq', c, p, ln, h) if h else L('enq', c, p, ln))
    return '\n'.join(out)


def gcl(seed):
    r = random.Random(1000 * 0 + seed)
    W, C = r.choice([(160, 640), (192, 640), (224, 640), (256, 640), (160, 800), (192, 800), (224, 960), (256, 960)])
    w, cc = W * 10 // 64, C * 10 // 64
    half = (W * 1000 // 800 - 40) // 2
    lines = ['cycle_ns %d' % C, 'op 0x80 %d' % W, 'op 0x7F %d' % (C - W), 'sdu 3 100', 'cool 300']
    e = [(0, 7, half, 0), (1, 7, half, 0), (2, 7, 64, 0), (3, 0, 100, 0), (4, 0, 300, 0), (5, 3, 300, 0), (6, 3, 122, 0),
         (cc + 1, 0, 64, 0), (cc + w - 14, 7, 100, 0), (cc + 40, 0, 200, 0), (cc + 60, 1, 64, 0), (cc + 61, 5, 64, 0), (cc + 62, 5, 64, 0),
         (2 * cc + 5, 7, 100, 0), (3 * cc, 7, 100, 0), (3 * cc + 1, 7, 100, 0)]
    e += random_traffic(r, 4 * cc, r.randint(5, 9), [0, 1, 2, 4, 5, 6, 7], [64, 100, 200, 500, 1000], (5, 80), cap=lambda p: max(64, ((W if p == 7 else C - W) * 5 // 4 - 20)))
    return emit('gcl', seed, lines, e)


def prio(seed):
    r = random.Random(2000 + seed)
    d = r.randint(0, 40)
    base = [(0, 0, 200), (1, 1, 64), (2, 2, 64), (3, 3, 64), (4, 4, 64), (5, 5, 64), (6, 6, 64), (7, 7, 64), (8, 3, 100), (9, 3, 101), (10, 3, 102), (11, 7, 80), (12, 7, 81),
            (60, 5, 500), (61, 0, 64), (62, 6, 64), (90, 2, 1500), (91, 7, 64), (92, 1, 64), (93, 4, 64), (200, 0, 64), (300, 4, 700), (301, 4, 701)]
    e = [(c + d, p, ln, 0) for (c, p, ln) in base]
    e += random_traffic(r, 520, r.randint(10, 18), list(range(8)), [64, 100, 200, 700, 1522], (0, 40))
    return emit('prio', seed, ['cool 200'], e)


def cbs(seed):
    r = random.Random(3000 + seed)
    r7 = r.choice([1.25e9, 2.5e9, 3.75e9, 5e9, 6.25e9, 7.5e9])
    two = r.random() < 0.5 and r7 <= 6.25e9
    lines = ['cbs 7 %d' % r7]
    e = [(0, 7, 100, 0), (1, 7, 100, 0), (2, 7, 100, 0), (3, 7, 100, 0), (4, 0, 1000, 0), (5, 0, 1000, 0), (6, 7, 200, 0), (7, 7, 64, 0), (100, 3, 500, 0), (101, 7, 100, 0),
         (230, 7, 100, 0), (231, 7, 100, 0), (232, 7, 1000, 0), (233, 7, 64, 0), (234, 5, 64, 0), (400, 7, 300, 0), (405, 7, 300, 0), (410, 0, 64, 0)]
    if two:
        r6 = r.choice([1.25e9, 2.5e9])
        if r6 + r7 <= 7.5e9:
            lines.append('cbs 6 %d' % r6)
            e += [(50, 6, 100, 0), (51, 6, 100, 0), (52, 6, 200, 0), (150, 6, 64, 0)]
    lines.append('cool 400')
    e += random_traffic(r, 520, r.randint(6, 12), [7, 7, 0, 3, 5], [64, 100, 300, 1000], (0, 60))
    return emit('cbs', seed, lines, e)


def cbsgate(seed):
    r = random.Random(4000 + seed)
    W = r.choice([256, 320, 384])
    unit = {256: 5e8, 320: 6.25e8, 384: 7.5e8}[W]
    up = r.choice([1, 2, 3, 4])
    cbs_rate = int(up * unit)
    lines = ['cycle_ns 640', 'op 0x80 %d' % W, 'op 0x7F %d' % (640 - W), 'cbs 7 %d' % cbs_rate, 'cool 600']
    e = [(0, 7, 100, 0), (1, 7, 100, 0), (2, 7, 100, 0), (3, 0, 300, 0), (4, 7, 64, 0), (60, 7, 100, 0), (120, 7, 100, 0), (121, 7, 100, 0), (122, 7, 100, 0), (123, 5, 64, 0),
         (300, 7, 100, 0), (301, 7, 100, 0)]
    e += random_traffic(r, 420, r.randint(4, 8), [7, 7, 0, 5], [64, 100, 200], (0, 50))
    return emit('cbsgate', seed, lines, e)


def psfp(seed):
    r = random.Random(5000 + seed)
    ids = r.sample(range(1, 40), 7)
    h1, h2, h3, h4, h5, h6, hu = ids
    S = r.choice([100, 150, 200])
    C0 = r.choice([640, 800, 1280]); cc0 = C0 * 10 // 64; w0 = cc0 // 2
    M = r.choice([150, 200, 300])
    C3 = r.choice([640, 800]); cc3 = C3 * 10 // 64; w3 = cc3 // 2
    B = r.choice([200, 300, 400]); rate = r.choice([1, 2])
    B1 = r.choice([100, 150]); EB = r.choice([300, 400])
    lines = ['cool 300',
             L('sfilter', 0, h1, -1, S, 2, -1, 0), L('sfilter', 1, h2, -1, 0, 0, -1, 0), L('sfilter', 2, h3, -1, 0, 1, -1, 0), L('sfilter', 3, h4, -1, 0, 3, -1, 0),
             L('sfilter', 4, h5, -1, 0, 2, 0, 0), L('sfilter', 5, h6, -1, 0, 2, 1, 0),
             L('sgate', 0, C0, 0), L('sop', 0, 1, 6, C0 // 2, -1), L('sop', 0, 0, -1, C0 - C0 // 2, -1),
             L('sgate', 1, C0, 0), L('sop', 1, 1, -1, C0, M),
             L('sgate', 2, 1000, 0), L('sop', 2, 1, -1, 1000, -1),
             L('sgate', 3, C3, 1), L('sop', 3, 1, -1, C3 // 2, -1), L('sop', 3, 0, -1, C3 - C3 // 2, -1),
             L('meter', 0, rate * 1000000000, B, 0, 0, 0), L('meter', 1, 1000000000, B1, 1000000000, EB, 0)]
    p2 = r.choice([0, 1, 2, 3, 4, 5, 7])
    pa = r.sample(range(8), 6)
    l1 = B - 64
    l2 = 65 + (rate - 1)
    e = [(5, pa[0], M - 72 + 22, h3), (6, pa[0], 73 + 22, h3),
         (10, p2, 100, h2), (w0 + 10, p2, 100, h2), (cc0 + 10, p2, 100, h2),
         (15, pa[1], S + 22, h1), (16, pa[1], S + 23, h1),
         (20, pa[2], 100, h4), (w3 + 12, pa[2], 100, h4), (cc3 + 10, pa[2], 100, h4),
         (30, pa[3], l1, h5), (31, pa[3], l2, h5),
         (40, pa[4], B1, h6), (41, pa[4], B1, h6),
         (w0 + 40, pa[5], 100, hu),
         (cc0 + 20, pa[0], 100, h3)]
    # the second interval of the octet gate: the frame at cc0 + 20 is fresh; random frames of an unrestricted stream (h1, within the maximum SDU) come after every anchor
    e += random_traffic(r, 2 * cc0 + 60, r.randint(4, 8), list(range(8)), [64, 100, S + 22], (0, 30), handle=h1)
    return emit('psfp', seed, lines, e)


def talker(seed):
    r = random.Random(6000 + seed)
    p = r.choice([2, 3, 4])
    f1 = r.choice([64, 100, 160]); f2 = r.choice([100, 200, 300])
    i1 = r.choice([125, 250]); i2 = r.choice([125, 250])
    m1 = r.choice([1, 2]); m2 = 1
    lines = ['talker', 'cool 300', L('stream', 1, p, f1, m1, i1, 42), L('stream', 2, p, f2, m2, i2, 42)]
    e = [(0, 0, 100, 0), (2, p, f1 + 22, 1), (3, p, f1 + 22, 1), (4, p, f1 + 22, 1), (10, p, f2 + 22, 2), (11, p, f2 + 22, 2), (30, 1, 300, 0), (40, 5, 64, 0)]
    e += random_traffic(r, 100, r.randint(3, 6), [q for q in range(8) if q != p], [64, 200, 500], (0, 300))
    e += [(9000, p, f1 + 22, 1), (9001, 0, 64, 0)]
    return emit('talker', seed, lines, e)


def pre(seed):
    r = random.Random(7000 + seed)
    cc = r.choice([200, 250]); o1c = r.choice([50, 60])
    C = cc * 64 // 10; o1 = o1c * 64 // 10
    rest = C - o1 - 480
    lines = ['pre 0', 'pre 1', 'cycle_ns %d' % C, 'op 0xFF %d' % o1, 'op 0xFF 160 hold', 'op 0xFF 160 release', 'op 0xFF 160 hold', 'op 0xFF %d release' % rest, 'cool 400']
    hs1 = cc + o1c
    L0 = r.choice([800, 1000, 1200])
    e = [(0, 0, L0, 0), (20, 7, 100, 0), (21, 7, 64, 0), (cc - 50, 0, 200, 0), (cc + 30, 7, 300, 0), (cc + 31, 0, 100, 0), (cc + 32, 1, 120, 0), (hs1 - 5, 0, 64, 0),
         (hs1 + 30, 7, 64, 0), (hs1 + 35, 0, 1200, 0), (cc + 150, 7, 500, 0), (cc + 151, 0, 300, 0)]
    e += random_traffic(r, 2 * cc + 20, r.randint(3, 6), [0, 1, 7, 6], [64, 150, 300, 800], (10, 80))
    return emit('pre', seed, lines, e)


def reconf(seed):
    r = random.Random(8000 + seed)
    CA = r.choice([800, 960, 1120]); WA = r.choice([256, 288, 320])
    CB = r.choice([960, 1280]); WB = r.choice([256, 288])
    colA = r.choice([300, 400, 500]); colB = r.choice([4000, 4100])
    lines = ['cycle_ns 640', 'op 0x80 192', 'op 0x7F 448', 'cool 400',
             L('cfg', colA, 20000, CA), L('cop', '0x80', WA), L('cop', '0x7F', CA - WA),
             L('cfg', colB, 20000, CB), L('cop', '0x80', WB), L('cop', '0x7F', CB - WB)]
    e = [(0, 7, 100, 0), (1, 7, 100, 0), (3, 0, 100, 0), (60, 0, 300, 0), (2700, 7, 100, 0), (3000, 7, 100, 0), (3001, 0, 200, 0), (3200, 7, 100, 0), (3400, 0, 100, 0), (3401, 7, 300, 0),
         (3900, 7, 100, 0), (4050, 7, 100, 0), (4400, 7, 100, 0), (4401, 0, 100, 0), (4600, 0, 300, 0), (4700, 7, 64, 0)]
    e += random_traffic(r, 700, r.randint(3, 6), [0, 7, 1], [64, 100, 200], (50, 300))
    e = [x for x in e if not (colA - 20 <= x[0] <= colA + 100 or colB - 20 <= x[0] <= colB + 100)] + [(5200, 7, 100, 0)]
    return emit('reconf', seed, lines, e)


GEN = {'gcl': gcl, 'prio': prio, 'cbs': cbs, 'cbsgate': cbsgate, 'psfp': psfp, 'talker': talker, 'pre': pre, 'reconf': reconf}


def text():
    parts = ['# Generated by tools/tsn/gen_seeds.py. Do not edit.']
    for b in BASES:
        for s in range(1, NSEEDS + 1):
            parts.append(GEN[b](s))
    return '\n'.join(parts) + '\n'


def main():
    t = text()
    p = HERE / 'sched_seeds.txt'
    if '--check' in sys.argv:
        if p.read_text() != t:
            raise SystemExit('tools/tsn/sched_seeds.txt is out of date: run tools/tsn/gen_seeds.py')
        print('sched_seeds.txt is current')
    else:
        p.write_text(t)


if __name__ == '__main__':
    main()
