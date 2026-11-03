import subprocess,collections,sys,re
data=sys.argv[1]
txt=subprocess.run(['perf','script','-i',data,'-F','ip,sym'],capture_output=True,text=True).stdout
tot=0; c=collections.Counter(); rt=0; leafs=collections.Counter()
for blk in txt.split('\n\n'):
    fr=[re.sub(r'^\s*\w+ ','',l).strip() for l in blk.strip().split('\n') if l.strip()]
    if not fr: continue
    tot+=1
    idx=[i for i,f in enumerate(fr) if 'run_thread' in f]
    if idx:
        rt+=1
        i=idx[0]
        callee=fr[i-1] if i>0 else 'self'
        m=re.search(r'(u0_\d+|dc\d+|dw\d+|[A-Za-z_0-9]+)$',callee)
        c[callee[-40:]]+=1
        leafs[re.sub(r'_RN\w*?(\d+)?(\w{1,3})?','',fr[0])[-50:]]+=1
print('total',tot,'under run_thread',rt,f'{100*rt/tot:.1f}%')
for k,n in c.most_common(12): print(f'{100*n/tot:5.2f}% {k}')
print('leafs')
for k,n in leafs.most_common(12): print(f'{100*n/tot:5.2f}% {k}')
