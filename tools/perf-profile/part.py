import subprocess,collections,sys,re
exec(open('owner.py').read().split("leaf=collections.Counter()")[0].replace("data=sys.argv[1]","data=sys.argv[1]"))
P=collections.Counter(); tot=0
for blk in txt.split('\n\n'):
    fr=[re.sub(r'^\s*\w+ ','',l).strip() for l in blk.strip().split('\n') if l.strip()]
    if not fr: continue
    tot+=1; cs=[cls(f) for f in fr]; L=cs[0]
    if 'run_thread' in cs: k='dynamic processes (under run_thread)'
    elif 'loop' in cs: k='false loop (self + its units)'
    elif L=='dc': k='dc self'
    elif L in('dw','run_dirty'): k='dw + run_dirty'
    elif L=='u0': k='unit bodies (outside loop/threads)'
    elif L=='static_eval' or ('static_eval' in cs and L=='other'): k='static_eval self + clocked groups'
    elif L=='kernel': k='kernel (outside threads)'
    else: k='other'
    P[k]+=1
for k,n in P.most_common(): print(f'{100*n/tot:5.1f}% {k}')
