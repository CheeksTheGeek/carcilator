#!/usr/bin/env python3
# gaps.py exe addrs win : within executed functions, unexecuted gaps between executed instructions, by class and gap size
import sys,re,subprocess,struct,bisect,collections
exe,addrf,win=sys.argv[1:4]
addrs=[int(x,16) for x in open(addrf).read().split()]
ilen={addrs[i]:addrs[i+1]-addrs[i] for i in range(len(addrs)-1)}
syms=[]
for l in subprocess.run(['nm','-C','-S','--defined-only',exe],capture_output=True,text=True).stdout.splitlines():
    q=l.split(None,3)
    if len(q)==4 and q[2] in 'tTwW': syms.append((int(q[0],16),int(q[1],16),q[3].strip()))
syms.sort(); starts=[s[0] for s in syms]
ex=set(a for a,c in struct.iter_unpack('<II',open(win,'rb').read()))
def cls(n):
    m=re.search(r'::(dw\d+|dc\d+_x|dc\d+|u\d+_\d+_s|u\d+_\d+_f|u\d+_\d+|crun\w*|cra\d+_\d+|ccm\w*|shs\d+|xaa\d+|xat\d+|static_eval\w*)(?:\b|$)',n)
    return re.sub(r'\d+','N',m.group(1)) if m else 'other'
# per function: instruction starts in [s,s+size)
ia=addrs
res=collections.defaultdict(lambda:[0,0,collections.Counter(),0])  # execbytes, gapbytes, gap histogram bytes, funcs
for s,z,n in syms:
    lo=bisect.bisect_left(ia,s); hi=bisect.bisect_left(ia,s+z)
    insn=ia[lo:hi]
    if not any(a in ex for a in insn): continue
    k=cls(n); r=res[k]; r[3]+=1
    gap=0
    for a in insn:
        L=ilen.get(a,4)
        if a in ex:
            if gap:
                b='<16' if gap<16 else '<64' if gap<64 else '<256' if gap<256 else '>=256'
                r[2][b]+=gap; r[1]+=gap; gap=0
            r[0]+=L
        else: gap+=L
    if gap:  # trailing
        r[2]['tail']+=gap; r[1]+=gap
print('class exec KB  gaps KB | gap bytes by size: <16 <64 <256 >=256 tail (KB)')
for k,r in sorted(res.items(),key=lambda kv:-kv[1][0]):
    h=r[2]
    print(f'{k:9s} {r[0]/1024:7.1f} {r[1]/1024:7.1f} | '+' '.join(f'{h[b]/1024:6.1f}' for b in ('<16','<64','<256','>=256','tail')),' funcs',r[3])
