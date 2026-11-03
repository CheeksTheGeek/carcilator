import subprocess,collections,sys,re
# owner.py <data> : bucket samples by (leaf class, owner)
data=sys.argv[1]
txt=subprocess.run(['perf','script','-i',data,'-F','ip,sym'],capture_output=True,text=True).stdout
def short(s):
    m=re.search(r'n_top_\w{14}\d+(\w+)$',s)
    m2=re.search(r'\d+m3(\w+)$',s)
    return s
def cls(s):
    if 'dc11288_loop0' in s or re.search(r'_loop\d+$',s): return 'loop'
    if re.search(r'dc\d+$',s): return 'dc'
    if re.search(r'dw\d+$',s): return 'dw'
    if 'run_dirty' in s: return 'run_dirty'
    if 'static_eval' in s: return 'static_eval'
    if 'static_comb' in s: return 'static_comb'
    if re.search(r'u0_\d+(_b)?$',s): return 'u0'
    if 'run_thread' in s: return 'run_thread'
    if 'notify_now' in s or 'subscribe' in s or 'pop_' in s or 'kernel' in s: return 'kernel'
    if 'smallvec' in s.lower() or 'bitvec' in s.lower(): return 'bitvec'
    return 'other'
leaf=collections.Counter(); own=collections.Counter(); tot=0
for blk in txt.split('\n\n'):
    fr=[re.sub(r'^\s*\w+ ','',l).strip() for l in blk.strip().split('\n') if l.strip()]
    if not fr: continue
    tot+=1
    cs=[cls(f) for f in fr]
    L=cs[0]
    if fr[0].startswith('[') or re.match(r'^\w+$',fr[0]) and False: pass
    # owner: first frame (from leaf up) that is loop, dc, run_thread, static_comb, dw, static_eval
    o='other'
    for c,f in zip(cs,fr):
        if c in('loop','dc','run_thread','static_comb'): o=c; break
        if c in ('dw','run_dirty'): o='dw/run_dirty-direct'; break
        if c=='static_eval': o='static_eval-direct'; break
    leaf[L]+=1; own[(o,L)]+=1
print('samples',tot)
for k,n in leaf.most_common(): print(f'leaf {k:12s} {100*n/tot:5.1f}%')
for k,n in own.most_common(18): print(f'owner {k[0]:20s} leaf {k[1]:12s} {100*n/tot:5.1f}%')
