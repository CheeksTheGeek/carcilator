#!/usr/bin/env python3
"""Generates tests/lrm/ch16/c16_gen_*.sv.  Expected counts come from the tiny reference model below, which is
written from the LRM definitions of 16.7 and 16.9 (a sequence attempt starting at tick i has a set of match end
ticks; `cover sequence` counts every match with multiplicity over distinct end points, 16.14.3)."""
import sys, os
N = 56   # ticks; the last 14 ticks are quiet so every attempt resolves inside the trace

def lfsr_bits(seed, density, n=N, quiet=14):
    x, out = seed, []
    for i in range(n):
        x = (x * 1103515245 + 12345) & 0x7fffffff
        v = ((x >> 16) % 100) < density
        out.append(1 if (v and i < n - quiet) else 0)
    return out

_b = lfsr_bits(23, 40); _b[N - 3] = 1     # a late b so strong obligations always resolve
SIG = {'a': lfsr_bits(11, 35), 'b': _b, 'c': lfsr_bits(37, 30), 'd': lfsr_bits(51, 55)}

class S:  # sequence node
    def render(self): raise NotImplementedError
    def ends(self, i): raise NotImplementedError
class B(S):
    def __init__(s, n): s.n = n
    def render(s): return s.n
    def ends(s, i): return {i} if i < N and SIG[s.n][i] else set()
class Nt(S):   # negated boolean !x
    def __init__(s, n): s.n = n
    def render(s): return '!' + s.n
    def ends(s, i): return {i} if i < N and not SIG[s.n][i] else set()
class T(S):    # `true
    def render(s): return '1'
    def ends(s, i): return {i} if i < N else set()
def rng(lo, hi): return '##%d' % lo if lo == hi else '##[%d:%s]' % (lo, '$' if hi is None else hi)
class Cat(S):
    def __init__(s, a, lo, hi, b): s.a, s.lo, s.hi, s.b = a, lo, hi, b
    def render(s): return '(%s %s %s)' % (s.a.render(), rng(s.lo, s.hi), s.b.render())
    def ends(s, i):
        r = set()
        for e in s.a.ends(i):
            hi = (N - e) if s.hi is None else s.hi
            for d in range(s.lo, hi + 1):
                r |= s.b.ends(e + d)
        return r
class Rep(S):
    def __init__(s, a, lo, hi): s.a, s.lo, s.hi = a, lo, hi
    def render(s):
        h = '$' if s.hi is None else s.hi
        return '(%s)[*%s]' % (s.a.render(), s.lo if s.lo == s.hi else '%s:%s' % (s.lo, h))
    def ends(s, i):
        r, cur, k = set(), s.a.ends(i), 1
        hi = N if s.hi is None else s.hi
        while cur and k <= hi:
            if k >= s.lo: r |= cur
            nxt = set()
            for e in cur: nxt |= s.a.ends(e + 1)
            cur, k = nxt, k + 1
        return r
class Goto(S):
    def __init__(s, n, lo, hi): s.n, s.lo, s.hi = n, lo, hi
    def render(s):
        h = '$' if s.hi is None else s.hi
        return '%s[->%s]' % (s.n, s.lo if s.lo == s.hi else '%s:%s' % (s.lo, h))
    def ends(s, i):
        r, cnt = set(), 0
        for j in range(i, N):
            if SIG[s.n][j]:
                cnt += 1
                if cnt >= s.lo and (s.hi is None or cnt <= s.hi): r.add(j)
        return r
class NonC(S):
    def __init__(s, n, lo, hi): s.n, s.lo, s.hi = n, lo, hi
    def render(s):
        h = '$' if s.hi is None else s.hi
        return '%s[=%s]' % (s.n, s.lo if s.lo == s.hi else '%s:%s' % (s.lo, h))
    def ends(s, i):
        # A nonconsecutive match may end on any quiet tick after its last b, so it runs to the end
        # of the observed window (N + 3 ticks, b low after the trace).
        r, cnt = set(), 0
        for j in range(i, N + 3):
            if j < N and SIG[s.n][j]: cnt += 1
            if cnt >= s.lo and (s.hi is None or cnt <= s.hi) and cnt >= 1: r.add(j)
        return r
class Bin(S):
    op = ''
    def __init__(s, a, b): s.a, s.b = a, b
    def render(s): return '(%s %s %s)' % (s.a.render(), s.op, s.b.render())
class And(Bin):
    op = 'and'
    def ends(s, i):
        return {max(x, y) for x in s.a.ends(i) for y in s.b.ends(i)}
class Or(Bin):
    op = 'or'
    def ends(s, i): return s.a.ends(i) | s.b.ends(i)
class Inter(Bin):
    op = 'intersect'
    def ends(s, i): return s.a.ends(i) & s.b.ends(i)
class Within(Bin):
    op = 'within'
    def ends(s, i):   # s.a within s.b: a's whole match lies inside b's match starting at i
        r = set()
        for e2 in s.b.ends(i):
            if any(e1 <= e2 for j in range(i, e2 + 1) for e1 in s.a.ends(j)): r.add(e2)
        return r
class Thr(S):
    def __init__(s, n, q): s.n, s.q = n, q
    def render(s): return '(%s throughout %s)' % (s.n, s.q.render())
    def ends(s, i):
        return {e for e in s.q.ends(i) if all(SIG[s.n][k] for k in range(i, e + 1))}
class First(S):
    def __init__(s, q): s.q = q
    def render(s): return 'first_match(%s)' % s.q.render()
    def ends(s, i):
        e = s.q.ends(i); return {min(e)} if e else set()

def cover_count(q): return sum(len(q.ends(i)) for i in range(N))
def prop_cover_count(q): return sum(1 for i in range(N) if q.ends(i))


# ---------------- properties (16.12): holds(i) for an evaluation starting at tick i ----------------
class P:  # property node
    def render(self): raise NotImplementedError
    def holds(self, i): raise NotImplementedError
class PS(P):   # a sequence used as a property: true iff the sequence has a match from i
    def __init__(s, q): s.q = q
    def render(s): return s.q.render()
    def holds(s, i): return bool(s.q.ends(i))
class PPending(P):   # `1 ##1 b[->n]` as a consequent: an attempt still waiting for its b's when the run ends is weak, not failed
    def __init__(s, q): s.q = q
    def render(s): return s.q.render()
    def holds(s, i): return True
class PNot(P):
    def __init__(s, p): s.p = p
    def render(s): return '(not %s)' % s.p.render()
    def holds(s, i): return not s.p.holds(i)
class PAnd(P):
    def __init__(s, p, q): s.p, s.q = p, q
    def render(s): return '(%s and %s)' % (s.p.render(), s.q.render())
    def holds(s, i): return s.p.holds(i) and s.q.holds(i)
class POr(P):
    def __init__(s, p, q): s.p, s.q = p, q
    def render(s): return '(%s or %s)' % (s.p.render(), s.q.render())
    def holds(s, i): return s.p.holds(i) or s.q.holds(i)
class PImplies(P):
    def __init__(s, p, q): s.p, s.q = p, q
    def render(s): return '(%s implies %s)' % (s.p.render(), s.q.render())
    def holds(s, i): return (not s.p.holds(i)) or s.q.holds(i)
class PIff(P):
    def __init__(s, p, q): s.p, s.q = p, q
    def render(s): return '(%s iff %s)' % (s.p.render(), s.q.render())
    def holds(s, i): return s.p.holds(i) == s.q.holds(i)
class PIf(P):
    def __init__(s, cond, p, q): s.cond, s.p, s.q = cond, p, q
    def render(s): return '(if (%s) %s else %s)' % (s.cond, s.p.render(), s.q.render())
    def holds(s, i): return s.p.holds(i) if SIG[s.cond][i] else s.q.holds(i)
class PImp(P):
    def __init__(s, q, p, overlap): s.q, s.p, s.ov = q, p, overlap
    def render(s): return '(%s %s %s)' % (s.q.render(), '|->' if s.ov else '|=>', s.p.render())
    def holds(s, i):
        return all(s.p.holds(e if s.ov else e + 1) for e in s.q.ends(i))
class PFb(P):   # followed-by: s #-# p / s #=# p
    def __init__(s, q, p, overlap): s.q, s.p, s.ov = q, p, overlap
    def render(s): return '(%s %s %s)' % (s.q.render(), '#-#' if s.ov else '#=#', s.p.render())
    def holds(s, i): return any(s.p.holds(e if s.ov else e + 1) for e in s.q.ends(i))
class PNext(P):
    def __init__(s, n, p, strong=False): s.n, s.p, s.st = n, p, strong
    def render(s): return '(%snexttime%s %s)' % ('s_' if s.st else '', '' if s.n == 1 else '[%d]' % s.n, s.p.render())
    def holds(s, i): return s.p.holds(i + s.n) if i + s.n < N else not s.st
class PAlways(P):
    def __init__(s, lo, hi, p): s.lo, s.hi, s.p = lo, hi, p
    def render(s): return '(always [%d:%d] %s)' % (s.lo, s.hi, s.p.render())
    def holds(s, i): return all(s.p.holds(k) for k in range(i + s.lo, min(i + s.hi, N - 1) + 1))
class PSEv(P):
    def __init__(s, lo, hi, p): s.lo, s.hi, s.p = lo, hi, p
    def render(s): return '(s_eventually [%d:%d] %s)' % (s.lo, s.hi, s.p.render())
    def holds(s, i): return any(s.p.holds(k) for k in range(i + s.lo, min(i + s.hi, N - 1) + 1))
class PUntil(P):
    def __init__(s, p, q, kw): s.p, s.q, s.kw = p, q, kw
    def render(s): return '(%s %s %s)' % (s.p.render(), s.kw, s.q.render())
    def holds(s, i):
        incl = 'with' in s.kw
        j = i
        while j < N and not s.q.holds(j):
            if not s.p.holds(j): return False
            j += 1
        if j >= N: return not s.kw.startswith('s_')      # q never seen: weak holds, strong fails
        return (not incl) or s.p.holds(j)

def prop_fail_count(p, starts=range(N)):
    return sum(1 for i in starts if not p.holds(i))
def acase(rid, p):
    """assert property (@(posedge clk) a |-> p)-style top-level property: counts failing attempts."""
    return (rid, 'assert property (@(posedge clk) %s) else {n}++;' % p.render(), prop_fail_count(p))


def prev(sig, i, k=1, gate=None):
    """sampled value k ticks in the past (16.9.3); with gate, the k-th strictly prior tick on which gate was true."""
    if gate is None:
        j = i - k
        return SIG[sig][j] if 0 <= j < N else 0
    cnt = 0
    for j in range(i - 1, -1, -1):
        if j < N and SIG[gate][j]:
            cnt += 1
            if cnt == k: return SIG[sig][j] if j < N else 0
    return 0
def ecase(rid, expr, f):
    return (rid, 'cover property (@(posedge clk) %s) {n}++;' % expr, sum(1 for i in range(N + 3) if f(i)))
def cur(sig, i): return SIG[sig][i] if i < N else 0

def sigdecl():
    out = []
    for n, v in SIG.items():
        bits = ''.join(map(str, v))
        out.append("  `SIG(%s, %d'b%s)" % (n, N, bits))
    return '\n'.join(out)

HEADER = '''// GENERATED by tests/lrm/lrmB/svagen.py -- do not edit.  Expected counts come from the reference model in that script
// (LRM 16.7/16.9 definitions); stimulus is loaded at each negedge, posedge p samples bit p-1 of each vector.
function automatic void chk(string id, bit ok);
  $display("%%s %%s", ok ? "PASS" : "FAIL", id);
endfunction
`define CLKGEN bit clk = 0; always #5 clk = ~clk; int tick = 0; always @(posedge clk) tick <= tick + 1;
`define SIG(s, v) bit s; localparam bit [0:%d] s``_V = v; initial s = s``_V[0]; always @(negedge clk) if (tick < %d) s <= s``_V[tick];
''' % (N - 1, N - 1)

def probe(name, rules):
    """rules: list of (rule_id, sv_statement_template using {n}, counter_name, expected)"""
    decls, stmts, checks = [], [], []
    for k, (rid, stmt, exp) in enumerate(rules):
        v = 'n%d' % k
        decls.append('  int %s = 0;' % v)
        stmts.append('  ' + stmt.replace('{n}', v))
        checks.append('    chk("%s", %s == %d);' % (rid, v, exp))
    return '''//// PROBE %s
module t;
  `CLKGEN
%s
%s
%s
  initial begin
    #(10*%d + 7);
%s
    $finish;
  end
endmodule
''' % (name, sigdecl(), '\n'.join(decls), '\n'.join(stmts), N + 2, '\n'.join(checks))

def seqcase(rid, q, kind='seq'):
    if kind == 'seq':
        return (rid, 'cover sequence (@(posedge clk) %s) {n}++;' % q.render(), cover_count(q))
    return (rid, 'cover property (@(posedge clk) %s) {n}++;' % q.render(), prop_cover_count(q))

def main(outdir):
    a, b, c, d = B('a'), B('b'), B('c'), B('d')
    cases = {}
    cases['concat'] = [
        seqcase('16.7.concat-delay1', Cat(a, 1, 1, b)),
        seqcase('16.7.concat-delay3', Cat(a, 3, 3, b)),
        seqcase('16.7.concat-delay0-fusion', Cat(a, 0, 0, b)),
        seqcase('16.7.concat-range', Cat(a, 1, 4, b)),
        seqcase('16.7.concat-range-from-zero', Cat(a, 0, 3, b)),
        seqcase('16.7.concat-range-unbounded', Cat(a, 2, None, b)),
        seqcase('16.7.concat-chain', Cat(Cat(a, 1, 1, b), 2, 2, c)),
        seqcase('16.7.concat-chain-ranges', Cat(Cat(a, 1, 2, b), 1, 3, c)),
        seqcase('16.7.concat-true-extension', Cat(Cat(a, 1, 1, b), 3, 3, T())),
        seqcase('16.7.property-coverage-once-per-attempt', Cat(a, 1, 4, b), 'prop'),
    ]
    cases['repeat'] = [
        seqcase('16.9.2.consec-exact', Rep(a, 2, 2)),
        seqcase('16.9.2.consec-range', Rep(a, 1, 3)),
        seqcase('16.9.2.consec-unbounded', Cat(Cat(a, 1, 1, Rep(b, 1, None)), 1, 1, c)),
        seqcase('16.9.2.consec-in-concat', Cat(Cat(a, 1, 1, Rep(b, 3, 3)), 1, 1, c)),
        seqcase('16.9.2.consec-of-sequence', Rep(Cat(a, 2, 2, b), 1, 2)),
        seqcase('16.9.2.goto-exact', Cat(Goto('b', 2, 2), 1, 1, c)),
        seqcase('16.9.2.goto-range', Cat(Cat(a, 1, 1, Goto('b', 2, 4)), 1, 1, c)),
        seqcase('16.9.2.goto-ends-at-match', Goto('b', 3, 3)),
        seqcase('16.9.2.nonconsec-exact', Cat(Cat(a, 1, 1, NonC('b', 2, 2)), 1, 1, c)),
        seqcase('16.9.2.nonconsec-extends-after-last', NonC('b', 2, 2)),
        seqcase('16.9.2.nonconsec-range', Cat(NonC('b', 1, 3), 1, 1, c)),
    ]
    cases['andor'] = [
        seqcase('16.9.5.and-same-start', And(Cat(a, 1, 1, b), Cat(a, 2, 2, c))),
        seqcase('16.9.5.and-end-is-later', And(Cat(a, 1, 3, b), Cat(d, 1, 2, c))),
        seqcase('16.9.7.or-union', Or(Cat(a, 1, 1, b), Cat(a, 2, 2, c))),
        seqcase('16.9.6.intersect-same-length', Inter(Cat(a, 1, 4, b), Cat(d, 2, 2, c))),
        seqcase('16.9.6.intersect-ranges', Inter(Cat(a, 1, 5, b), Cat(d, 1, 5, c))),
        seqcase('16.9.8.first_match-delay-range', First(Cat(a, 1, 5, b))),
        seqcase('16.9.8.first_match-in-concat', Cat(First(Cat(a, 1, 5, b)), 1, 1, c)),
        seqcase('16.9.8.first_match-goto', First(Cat(a, 1, 1, Goto('b', 1, 3)))),
    ]
    cases['within'] = [
        seqcase('16.9.9.throughout', Thr('d', Cat(a, 1, 1, Cat(b, 1, 2, c)))),
        seqcase('16.9.9.throughout-range', Thr('d', Cat(a, 1, 4, b))),
        seqcase('16.9.10.within', Within(B('c'), Cat(a, 1, 5, b))),
        seqcase('16.9.10.within-seq', Within(Cat(c, 1, 1, d), Cat(a, 1, 6, b))),
    ]

    A = lambda: PS(B('a'))
    pb, pc, pd = PS(b), PS(c), PS(d)
    ia = lambda p: PImp(B('a'), p, True)           # a |-> p
    cases['prop_impl'] = [
        acase('16.12.7.overlapped-impl', ia(PS(Cat(b, 1, 1, c)))),
        acase('16.12.7.nonoverlapped-impl', PImp(B('a'), pb, False)),
        acase('16.12.7.impl-delay-range', ia(PS(Cat(T(), 1, 3, b)))),
        acase('16.12.7.impl-seq-antecedent-multi-match', PImp(Cat(a, 1, 2, b), pc, False)),
        acase('16.12.7.impl-seq-antecedent-overlap', PImp(Cat(a, 1, 1, b), PS(Cat(c, 1, 1, d)), True)),
        acase('16.12.7.vacuous-pass-no-fail', PImp(Cat(a, 1, 1, Cat(b, 1, 1, c)), pd, True)),
        acase('16.12.7.impl-equals-delay1', ia(PS(Cat(T(), 1, 1, b)))),
        acase('16.12.7.impl-consequent-first-match', ia(PS(First(Cat(T(), 1, 4, b))))),
        acase('16.12.7.impl-consequent-repeat', ia(PS(Rep(b, 2, 2)))),
        acase('16.12.7.impl-consequent-goto', ia(PPending(Cat(T(), 1, 1, Goto('b', 2, 2))))),
    ]
    cases['prop_ops'] = [
        acase('16.12.3.not', ia(PNot(PS(Cat(b, 1, 1, c))))),
        acase('16.12.4.or', ia(POr(PS(Cat(b, 1, 1, c)), PS(Cat(c, 1, 1, b))))),
        acase('16.12.5.and', ia(PAnd(PS(Cat(T(), 1, 1, b)), PS(Cat(T(), 2, 2, c))))),
        acase('16.12.6.if-else', ia(PIf('b', PS(Cat(T(), 1, 1, c)), PS(Cat(T(), 1, 1, d))))),
        acase('16.12.8.implies', ia(PImplies(PS(Cat(T(), 1, 1, b)), PS(Cat(T(), 1, 1, c))))),
        acase('16.12.8.iff', ia(PIff(PS(Cat(T(), 1, 1, b)), PS(Cat(T(), 1, 1, c))))),
        acase('16.12.9.followed-by-overlapped', PImp(d, PFb(Cat(a, 1, 2, b), pc, True), True)),
        acase('16.12.9.followed-by-nonoverlapped', PImp(d, PFb(Cat(a, 1, 2, b), pc, False), True)),
        acase('16.12.10.nexttime', ia(PNext(1, pb))),
        acase('16.12.10.nexttime-n', ia(PNext(3, pb))),
        acase('16.12.10.s_nexttime', ia(PNext(2, pb, True))),
        acase('16.12.11.always-range', ia(PAlways(1, 3, pb))),
        acase('16.12.11.always-range-from-zero', ia(PAlways(0, 2, pd))),
        acase('16.12.13.s_eventually-range', ia(PSEv(1, 4, pb))),
        acase('16.12.12.until', ia(PUntil(PS(Nt('c')), pb, 'until'))),
        acase('16.12.12.until_with', ia(PUntil(PS(Nt('c')), pb, 'until_with'))),
        acase('16.12.12.s_until', ia(PUntil(PS(Nt('c')), pb, 's_until'))),
        acase('16.12.12.s_until_with', ia(PUntil(PS(Nt('c')), pb, 's_until_with'))),
        acase('16.12.12.until-sequence-operands', ia(PUntil(PS(Cat(Nt('c'), 1, 1, T())), PS(Cat(b, 1, 1, d)), 'until'))),
    ]

    cases['sampled'] = [
        ecase('16.9.3.rose', '$rose(a)', lambda i: cur('a', i) and not prev('a', i)),
        ecase('16.9.3.fell', '$fell(a)', lambda i: (not cur('a', i)) and prev('a', i)),
        ecase('16.9.3.stable', '$stable(a)', lambda i: cur('a', i) == prev('a', i)),
        ecase('16.9.3.changed', '$changed(a)', lambda i: cur('a', i) != prev('a', i)),
        ecase('16.9.3.rose-uses-lsb-of-vector', '$rose({b, a})', lambda i: cur('a', i) and not prev('a', i)),
        ecase('16.9.3.changed-vector', '$changed({b, a})', lambda i: (cur('a', i), cur('b', i)) != (prev('a', i), prev('b', i))),
        ecase('16.9.3.past-1', '$past(a)', lambda i: prev('a', i)),
        ecase('16.9.3.past-3', '$past(a, 3)', lambda i: prev('a', i, 3)),
        ecase('16.9.3.past-gated', '$past(a, 1, b)', lambda i: prev('a', i, 1, 'b')),
        ecase('16.9.3.past-gated-2', '$past(a, 2, b)', lambda i: prev('a', i, 2, 'b')),
        ecase('16.9.3.past-of-expression', '$past(a & ~b)', lambda i: prev('a', i) and not prev('b', i)),
        ecase('16.9.3.sampled-in-assertion', '$sampled(a)', lambda i: cur('a', i)),
        ecase('16.9.3.rose-explicit-clock', '$rose(a, @(posedge clk))', lambda i: cur('a', i) and not prev('a', i)),
        ecase('16.9.3.past-empty-ticks-arg', '$past(a, , b)', lambda i: prev('a', i, 1, 'b')),
        ecase('16.9.3.stable-in-expression', 'a && $stable(b)', lambda i: cur('a', i) and cur('b', i) == prev('b', i)),
    ]
    os.makedirs(outdir, exist_ok=True)
    for name, rules in cases.items():
        with open(os.path.join(outdir, 'c16_gen_%s.sv' % name), 'w') as f:
            if name in ('prop_ops', 'sampled'):     # one design per rule: a single unsupported operator must not hide the others
                f.write(HEADER + ''.join(probe('%s_%d' % (name, k), [r]) for k, r in enumerate(rules)))
            else:
                f.write(HEADER + probe(name, rules))

if __name__ == '__main__':
    main(sys.argv[1])
