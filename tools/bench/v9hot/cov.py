#!/usr/bin/env python3
# cov.py BIN perf-report.txt : per class samples%, #functions executed, bytes of executed fns; bytes to 90% of samples
import sys,re,subprocess,collections
bin_,rep=sys.argv[1],sys.argv[2]
sz={}
for l in subprocess.run(['nm','-S','--defined-only',bin_],capture_output=True,text=True).stdout.splitlines():
    p=l.split(None,3)
    if len(p)==4 and p[2] in 'tTwW': sz[p[3]]=int(p[1],16)
def short(n):
    for k in range(len(n)-1,0,-1):
        m=re.search(r'(\d+)$',n[:k])
        pass
    # v0: ...<len><ident>
    for i in range(len(n)):
        j=i
        while j<len(n) and n[j].isdigit(): j+=1
        if j>i and j<len(n) and int(n[i:j])==len(n)-j and (n[j].isalpha() or n[j]=='_'): return n[j:]
    return n
def cls(nm):
    if re.fullmatch(r'dc\d+_x',nm): return 'dc_x'
    if re.fullmatch(r'dc\d+',nm): return 'dc'
    if re.fullmatch(r'dw\d+',nm): return 'dw'
    if re.fullmatch(r'u\d+_\d+_s',nm): return 'u_s'
    if re.fullmatch(r'u\d+_\d+_f',nm): return 'u_f'
    if re.fullmatch(r'u\d+_\d+(_q\w)?',nm): return 'u'
    if re.fullmatch(r'crun\d*',nm): return 'crun'
    if re.fullmatch(r'sh[a-z]+\d+',nm): return nm.rstrip('0123456789')
    if re.fullmatch(r'cra\d+_\d+',nm): return 'cra'
    if re.fullmatch(r'xa[at]\d+',nm): return 'xa'
    if nm=='static_eval': return 'static_eval'
    return 'other'
rows=[]
for l in open(rep):
    m=re.match(r'\s*([\d.]+)%\s+\[.\]\s+(\S.*)$',l)
    if not m: continue
    n=m.group(2).strip(); rows.append((float(m.group(1)),n,sz.get(n,0)))
rows.sort(reverse=True)
tot=sum(r[0] for r in rows)
C=collections.defaultdict(lambda:[0,0,0])
for p,n,s in rows:
    c=cls(short(n)); C[c][0]+=p; C[c][1]+=1; C[c][2]+=s
print('total%%=%.1f fns=%d bytes=%dKB'%(tot,len(rows),sum(r[2] for r in rows)//1024))
for c,(p,k,s) in sorted(C.items(),key=lambda x:-x[1][0]): print('%-12s %5.1f%% fns %5d  KB %6d'%(c,p,k,s//1024))
for lim in (50,80,90,95):
    acc=0;b=0;k=0
    for p,n,s in rows:
        acc+=p;b+=s;k+=1
        if acc>=lim*tot/100: break
    print('to %d%%: %d fns %d KB'%(lim,k,b//1024))
