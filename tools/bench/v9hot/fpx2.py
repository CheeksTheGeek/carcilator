#!/usr/bin/env python3
# fpx2.py (v0-mangled symbols: no demangler needed) exe addrs.txt win0 win1 ... : exact executed footprint per window (ss.c single-step census), by symbol class
import sys,re,subprocess,struct,bisect,collections
exe,addrf=sys.argv[1:3]; wins=sys.argv[3:]
addrs=[int(x,16) for x in open(addrf).read().split()]
ia=addrs; ilen={}
for i in range(len(ia)-1): ilen[ia[i]]=ia[i+1]-ia[i]
syms=[]
for l in subprocess.run(['nm','-S','--defined-only',exe],capture_output=True,text=True).stdout.splitlines():
    q=l.split(None,3)
    if len(q)==4 and q[2] in 'tTwW': syms.append((int(q[0],16),int(q[1],16),q[3].strip()))
syms.sort(); starts=[s[0] for s in syms]
def short(n):
    for i in range(len(n)):
        j=i
        while j<len(n) and n[j].isdigit(): j+=1
        if j>i and j<len(n) and int(n[i:j])==len(n)-j and (n[j].isalpha() or n[j]=='_'): return n[j:]
    return n
def cls(n):
    n='::'+short(n)
    m=re.search(r'::(dw\d+|dc\d+_x|dc\d+|u\d+_\d+_s|u\d+_\d+_f|u\d+_\d+|u\d+_f|u\d+_s|u\d+|crun\w*|cra\d+_\d+|ccm\w*|shs\d+|xaa\d+|xat\d+|static_eval\w*|trig\w*)(?:\b|$)',n)
    return re.sub(r'\d+','N',m.group(1)) if m else 'other'
def fsym(a):
    i=bisect.bisect_right(starts,a)-1
    if i>=0 and a<syms[i][0]+max(syms[i][1],1): return i
    return -1
W=[]
for w in wins:
    d={}
    b=open(w,'rb').read()
    for a,c in struct.iter_unpack('<II',b): d[a]=c
    W.append(d)
nw=len(W)
cache={}
def sy(a):
    if a not in cache: cache[a]=fsym(a)
    return cache[a]
# per window per class: bytes, lines, funcs, dyn
agg=[collections.defaultdict(lambda:[0,set(),set(),0]) for _ in range(nw)]
for w,d in enumerate(W):
    for a,c in d.items():
        i=sy(a); k=cls(syms[i][2]) if i>=0 else 'nosym'
        t=agg[w][k]; L=ilen.get(a,4); t[0]+=L; t[3]+=c
        for x in range(a>>6,((a+L-1)>>6)+1): t[1].add(x)
        t[2].add(i)
# every-window set
inter=set(W[0])
for d in W[1:]: inter&=set(d)
union=set()
for d in W: union|=set(d)
ia_=collections.defaultdict(lambda:[0,set(),set()])
for a in inter:
    i=sy(a); k=cls(syms[i][2]) if i>=0 else 'nosym'
    t=ia_[k]; L=ilen.get(a,4); t[0]+=L
    for x in range(a>>6,((a+L-1)>>6)+1): t[1].add(x)
    t[2].add(i)
tot_dyn=sum(sum(d.values()) for d in W)/nw
print(f'windows {nw}; steps/window {tot_dyn:.0f}; instr addrs per window {[len(d) for d in W]}; union {len(union)}; every-window {len(inter)}')
print(f'{"class":10s} {"exec KB/win":>11s} {"lines KB/win":>12s} {"funcs":>6s} {"dyn %":>6s} | {"every-win KB":>12s} {"lines KB":>9s} {"funcs":>6s} | text KB(nm)')
tx=collections.Counter()
for s,z,n in syms: tx[cls(n)]+=z
keys=sorted(set(k for a in agg for k in a),key=lambda k:-sum(a[k][1].__len__() for a in agg if k in a))
T=[0,0,0,0]
for k in keys:
    eb=sum(a[k][0] for a in agg if k in a)/nw; ln=sum(len(a[k][1]) for a in agg if k in a)/nw
    fn=len(set().union(*[a[k][2] for a in agg if k in a])); dy=sum(a[k][3] for a in agg if k in a)/nw
    ib=ia_[k][0] if k in ia_ else 0; il=len(ia_[k][1]) if k in ia_ else 0; ifn=len(ia_[k][2]) if k in ia_ else 0
    print(f'{k:10s} {eb/1024:11.1f} {ln*64/1024:12.1f} {fn:6d} {100*dy/tot_dyn:6.1f} | {ib/1024:12.1f} {il*64/1024:9.1f} {ifn:6d} | {tx[k]/1024:8.0f}')
    T[0]+=eb;T[1]+=ln*64;T[2]+=ib;T[3]+=il*64
print(f'TOTAL exec {T[0]/1024:.0f} KB/win, lines {T[1]/1024:.0f} KB/win; every-window exec {T[2]/1024:.0f} KB lines {T[3]/1024:.0f} KB')
# hotness: cumulative bytes covering 50/90/99/99.9 % of dynamic instrs (window 0)
d=W[0]; items=sorted(d.items(),key=lambda kv:-kv[1]); tot=sum(d.values()); acc=0; by=0; marks=[0.5,0.8,0.9,0.99,0.999]; mi=0
for a,c in items:
    acc+=c; by+=ilen.get(a,4)
    while mi<len(marks) and acc>=marks[mi]*tot: print(f'  {marks[mi]*100:.1f}% of dynamic instructions in {by/1024:.0f} KB of code'); mi+=1
